//! The flat, word level netlist the simulator runs.
//!
//! Every cell output is one [`Signal`], and every cell input reads exactly
//! one whole signal. Where the design connects part of a signal, or joins
//! several, elaboration has inserted explicit wiring cells, so nothing
//! downstream ever handles individual bits.

use std::collections::BTreeMap;

use crate::cell::CellKind;
use crate::ir::{Dir, Param};
use crate::value::Value;

#[derive(Copy, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Debug)]
pub struct SignalId(pub u32);

#[derive(Copy, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Debug)]
pub struct CellId(pub u32);

impl SignalId {
    pub fn index(self) -> usize {
        self.0 as usize
    }
}

impl CellId {
    pub fn index(self) -> usize {
        self.0 as usize
    }
}

/// What gives a signal its value.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum Driver {
    /// A top level input; `port` indexes [`Netlist::ports`].
    Input {
        port: usize,
    },
    /// A cell output; `pin` indexes that cell's `outputs`.
    Cell {
        cell: CellId,
        pin: usize,
    },
    Const(Value),
}

#[derive(Clone, Debug)]
pub struct Signal {
    pub width: u32,
    pub driver: Driver,
    /// The value the design asks this signal to have at power-up, from a
    /// declaration such as `reg q = 1;`. Bits it does not set are X. Only
    /// a flop or latch output can honor it.
    pub init: Option<Value>,
}

/// A cell port and the signal on it.
#[derive(Clone, Debug)]
pub struct Pin {
    pub port: String,
    pub signal: SignalId,
}

#[derive(Clone, Debug)]
pub struct Cell {
    /// Hierarchical name, such as `cpu.alu.$add$alu.v:12$3`.
    pub name: String,
    pub kind: CellKind,
    pub params: BTreeMap<String, Param>,
    pub inputs: Vec<Pin>,
    pub outputs: Vec<Pin>,
    pub src: Option<String>,
}

impl Cell {
    pub fn input(&self, port: &str) -> Option<SignalId> {
        self.inputs
            .iter()
            .find(|pin| pin.port == port)
            .map(|pin| pin.signal)
    }

    pub fn output(&self, port: &str) -> Option<SignalId> {
        self.outputs
            .iter()
            .find(|pin| pin.port == port)
            .map(|pin| pin.signal)
    }

    pub fn param_bits(&self, name: &str) -> Option<&Value> {
        match self.params.get(name) {
            Some(Param::Bits(value)) => Some(value),
            _ => None,
        }
    }

    pub fn param_u64(&self, name: &str) -> Option<u64> {
        self.param_bits(name).and_then(Value::to_u64)
    }
}

/// A run of bits inside a named net or port.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum Part {
    Signal {
        signal: SignalId,
        offset: u32,
        width: u32,
    },
    /// Constant bits, including Z for bits nothing drives.
    Const(Value),
}

impl Part {
    pub fn width(&self) -> u32 {
        match self {
            Part::Signal { width, .. } => *width,
            Part::Const(value) => value.width(),
        }
    }
}

/// A name from the design and where its bits live, least significant part
/// first. This is what probes and waveform comparison look signals up by.
#[derive(Clone, Debug)]
pub struct NamedNet {
    /// Hierarchical name, such as `cpu.alu.sum`.
    pub name: String,
    pub public: bool,
    pub width: u32,
    pub parts: Vec<Part>,
    pub init: Option<Value>,
    pub src: Option<String>,
}

#[derive(Clone, Debug)]
pub struct TopPort {
    pub name: String,
    pub dir: Dir,
    pub width: u32,
    /// The signal an input port drives. `None` for outputs.
    pub signal: Option<SignalId>,
    pub parts: Vec<Part>,
}

#[derive(Clone, Debug, Default)]
pub struct Netlist {
    /// Name of the top module.
    pub name: String,
    pub signals: Vec<Signal>,
    pub cells: Vec<Cell>,
    pub nets: Vec<NamedNet>,
    pub ports: Vec<TopPort>,
    /// Bits that a cell reads but nothing drives. They read as Z.
    pub undriven_bits: u32,
    /// Bits with more than one driver, resolved through `$creda_resolve`.
    pub multi_driven_bits: u32,
}

impl Netlist {
    pub fn signal(&self, id: SignalId) -> &Signal {
        &self.signals[id.index()]
    }

    pub fn cell(&self, id: CellId) -> &Cell {
        &self.cells[id.index()]
    }

    /// A readable name for a signal: the input port it comes from, a net
    /// that names exactly this signal (public and short names preferred),
    /// or failing those the cell pin that drives it.
    pub fn signal_name(&self, id: SignalId) -> String {
        let signal = self.signal(id);
        if let Driver::Input { port } = signal.driver {
            return self.ports[port].name.clone();
        }
        let whole = Part::Signal {
            signal: id,
            offset: 0,
            width: signal.width,
        };
        let named = self
            .nets
            .iter()
            .filter(|net| net.parts.len() == 1 && net.parts[0] == whole)
            .min_by_key(|net| (!net.public, net.name.len(), net.name.as_str()));
        match (named, &signal.driver) {
            (Some(net), _) => net.name.clone(),
            (None, Driver::Cell { cell, pin }) => {
                let cell = self.cell(*cell);
                format!("{}.{}", cell.name, cell.outputs[*pin].port)
            }
            (None, Driver::Const(value)) => format!("{value:?}"),
            (None, Driver::Input { .. }) => unreachable!("handled above"),
        }
    }
}
