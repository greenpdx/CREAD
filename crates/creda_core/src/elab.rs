//! Elaboration: from the hierarchical bit level IR to the flat word level
//! [`Netlist`].
//!
//! 1. **Flatten.** Module instances are expanded. Wires joined through
//!    ports become one wire; a port tied to a constant makes its wire
//!    constant.
//! 2. **Drivers.** Every cell output and top level input becomes a signal.
//!    Bits with several drivers get a `$creda_resolve` cell.
//! 3. **Bits to words.** A cell input that is exactly one whole signal reads
//!    it directly. Anything else gets a `$slice` or `$creda_join` inserted,
//!    shared between all readers of the same bits.
//!
//! An unknown or unsupported cell is an error that names the cell. Nothing
//! is skipped silently.

use std::collections::{BTreeMap, HashMap};
use std::fmt;

use crate::cell::{self, CellKind};
use crate::ir::{BitRef, Conn, Design, Dir, Instance, Param};
use crate::netlist::{
    Cell, CellId, Driver, NamedNet, Netlist, Part, Pin, Signal, SignalId, TopPort,
};
use crate::value::{Bit, Value};

#[derive(Clone, PartialEq, Eq, Debug)]
pub enum ElabError {
    /// A cell type that is neither supported nor the name of a module.
    UnknownCell {
        cell: String,
        kind: String,
        src: Option<String>,
    },
    /// A cell type Yosys can emit that CReda refuses, and why.
    RejectedCell {
        cell: String,
        kind: String,
        reason: &'static str,
        src: Option<String>,
    },
    RecursiveModule {
        module: String,
    },
    NoSuchPort {
        instance: String,
        module: String,
        port: String,
    },
    PortWidth {
        instance: String,
        port: String,
        port_width: usize,
        connected: usize,
    },
    /// A primitive cell port with no usable direction.
    PortDirection {
        cell: String,
        port: String,
    },
}

impl fmt::Display for ElabError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let at = |src: &Option<String>| match src {
            Some(src) => format!(" ({src})"),
            None => String::new(),
        };
        match self {
            ElabError::UnknownCell { cell, kind, src } => write!(
                f,
                "cell `{cell}`{} has unknown type `{kind}`: it is not a supported cell \
                 and no module has that name",
                at(src)
            ),
            ElabError::RejectedCell {
                cell,
                kind,
                reason,
                src,
            } => write!(
                f,
                "cell `{cell}`{} has unsupported type `{kind}`: {reason}",
                at(src)
            ),
            ElabError::RecursiveModule { module } => {
                write!(f, "module `{module}` instantiates itself")
            }
            ElabError::NoSuchPort {
                instance,
                module,
                port,
            } => write!(
                f,
                "instance `{instance}` connects port `{port}`, which module `{module}` does not have"
            ),
            ElabError::PortWidth {
                instance,
                port,
                port_width,
                connected,
            } => write!(
                f,
                "instance `{instance}` connects {connected} bits to port `{port}`, \
                 which is {port_width} bits wide"
            ),
            ElabError::PortDirection { cell, port } => write!(
                f,
                "cell `{cell}` port `{port}` has no direction, or is bidirectional"
            ),
        }
    }
}

impl std::error::Error for ElabError {}

pub fn elaborate(design: &Design) -> Result<Netlist, ElabError> {
    let flat = Flat::new(design)?;
    Builder::new(flat.wires.len()).build(design, flat)
}

/// Flat wires with union-find, so wires joined through module ports become
/// one. A set may also be tied to a constant.
#[derive(Default)]
struct Wires {
    parent: Vec<u32>,
    tied: Vec<Option<Bit>>,
}

impl Wires {
    fn len(&self) -> usize {
        self.parent.len()
    }

    fn alloc(&mut self, count: u32) -> u32 {
        let base = self.parent.len() as u32;
        self.parent.extend(base..base + count);
        self.tied.resize(self.parent.len(), None);
        base
    }

    fn find(&mut self, mut wire: u32) -> u32 {
        while self.parent[wire as usize] != wire {
            let grandparent = self.parent[self.parent[wire as usize] as usize];
            self.parent[wire as usize] = grandparent;
            wire = grandparent;
        }
        wire
    }

    fn unite(&mut self, x: BitRef, y: BitRef) {
        match (x, y) {
            (BitRef::Wire(a), BitRef::Wire(b)) => {
                let (a, b) = (self.find(a), self.find(b));
                if a != b {
                    self.parent[b as usize] = a;
                    self.tied[a as usize] = self.tied[a as usize].or(self.tied[b as usize]);
                }
            }
            (BitRef::Wire(wire), BitRef::Const(bit)) | (BitRef::Const(bit), BitRef::Wire(wire)) => {
                let root = self.find(wire);
                self.tied[root as usize].get_or_insert(bit);
            }
            (BitRef::Const(_), BitRef::Const(_)) => {}
        }
    }

    fn canonical(&mut self, bit: BitRef) -> BitRef {
        match bit {
            BitRef::Wire(wire) => {
                let root = self.find(wire);
                self.tied[root as usize].map_or(BitRef::Wire(root), BitRef::Const)
            }
            constant => constant,
        }
    }
}

struct FlatNet {
    name: String,
    bits: Vec<BitRef>,
    public: bool,
    init: Option<Value>,
    src: Option<String>,
}

/// The design with all module instances expanded, still at bit level.
struct Flat {
    wires: Wires,
    cells: Vec<Instance>,
    nets: Vec<FlatNet>,
}

impl Flat {
    fn new(design: &Design) -> Result<Flat, ElabError> {
        let by_name: HashMap<&str, usize> = design
            .modules
            .iter()
            .enumerate()
            .map(|(index, module)| (module.name.as_str(), index))
            .collect();
        let mut flat = Flat {
            wires: Wires::default(),
            cells: Vec::new(),
            nets: Vec::new(),
        };
        // The top module is expanded first, so its wires are numbered from
        // zero exactly as in the IR and its ports need no translation.
        flat.expand(design, &by_name, design.top, "", true, &mut Vec::new())?;

        let wires = &mut flat.wires;
        for bits in flat
            .cells
            .iter_mut()
            .flat_map(|cell| cell.conns.iter_mut().map(|conn| &mut conn.bits))
            .chain(flat.nets.iter_mut().map(|net| &mut net.bits))
        {
            for bit in bits {
                *bit = wires.canonical(*bit);
            }
        }
        Ok(flat)
    }

    /// Expands one module instance and returns the flat index of its wire 0.
    fn expand(
        &mut self,
        design: &Design,
        by_name: &HashMap<&str, usize>,
        index: usize,
        prefix: &str,
        public: bool,
        stack: &mut Vec<usize>,
    ) -> Result<u32, ElabError> {
        let module = &design.modules[index];
        if stack.contains(&index) {
            return Err(ElabError::RecursiveModule {
                module: module.name.clone(),
            });
        }
        stack.push(index);

        let base = self.wires.alloc(module.wire_count);
        let place = |bit: &BitRef| match *bit {
            BitRef::Wire(wire) => BitRef::Wire(base + wire),
            constant => constant,
        };

        for net in &module.nets {
            self.nets.push(FlatNet {
                name: format!("{prefix}{}", net.name),
                bits: net.bits.iter().map(place).collect(),
                public: public && net.public,
                init: net.init.clone(),
                src: net.src.clone(),
            });
        }

        for instance in &module.instances {
            let name = format!("{prefix}{}", instance.name);
            let conns: Vec<Conn> = instance
                .conns
                .iter()
                .map(|conn| Conn {
                    port: conn.port.clone(),
                    dir: conn.dir,
                    bits: conn.bits.iter().map(place).collect(),
                })
                .collect();

            let Some(&child_index) = by_name.get(instance.kind.as_str()) else {
                self.cells.push(Instance {
                    name,
                    conns,
                    ..instance.clone()
                });
                continue;
            };

            let child = &design.modules[child_index];
            let child_base = self.expand(
                design,
                by_name,
                child_index,
                &format!("{name}."),
                public && instance.public,
                stack,
            )?;
            for conn in conns {
                // No bits: the port left unconnected, as `.port()` is in
                // Verilog. An output so goes nowhere; an input floats.
                if conn.bits.is_empty() {
                    continue;
                }
                let port = child
                    .ports
                    .iter()
                    .find(|port| port.name == conn.port)
                    .ok_or_else(|| ElabError::NoSuchPort {
                        instance: name.clone(),
                        module: child.name.clone(),
                        port: conn.port.clone(),
                    })?;
                if port.bits.len() != conn.bits.len() {
                    return Err(ElabError::PortWidth {
                        instance: name,
                        port: conn.port,
                        port_width: port.bits.len(),
                        connected: conn.bits.len(),
                    });
                }
                for (inside, outside) in port.bits.iter().zip(conn.bits) {
                    let inside = match *inside {
                        BitRef::Wire(wire) => BitRef::Wire(child_base + wire),
                        constant => constant,
                    };
                    self.wires.unite(inside, outside);
                }
            }
        }

        stack.pop();
        Ok(base)
    }
}

/// Builds the word level netlist from the flat design.
struct Builder {
    netlist: Netlist,
    /// Every signal bit that drives each flat wire.
    drivers: Vec<Vec<(SignalId, u32)>>,
    /// The one place each wire's value is read from, once drivers are
    /// resolved. `None` means nothing drives it.
    source: Vec<Option<(SignalId, u32)>>,
    undriven_seen: Vec<bool>,
    slices: HashMap<(SignalId, u32, u32), SignalId>,
    consts: HashMap<Value, SignalId>,
    joins: HashMap<Vec<SignalId>, SignalId>,
}

impl Builder {
    fn new(wire_count: usize) -> Builder {
        Builder {
            netlist: Netlist::default(),
            drivers: vec![Vec::new(); wire_count],
            source: vec![None; wire_count],
            undriven_seen: vec![false; wire_count],
            slices: HashMap::new(),
            consts: HashMap::new(),
            joins: HashMap::new(),
        }
    }

    fn build(mut self, design: &Design, mut flat: Flat) -> Result<Netlist, ElabError> {
        let top = design.top();
        self.netlist.name = top.name.clone();

        // Top level ports. Inputs and bidirectional ports are signals driven
        // from outside.
        let mut port_bits = Vec::new();
        for (index, port) in top.ports.iter().enumerate() {
            let bits: Vec<BitRef> = port
                .bits
                .iter()
                .map(|bit| flat.wires.canonical(*bit))
                .collect();
            let width = bits.len() as u32;
            let signal = (port.dir != Dir::Out).then(|| {
                let signal = self.add_signal(width, Driver::Input { port: index });
                self.drive(&bits, signal);
                signal
            });
            self.netlist.ports.push(TopPort {
                name: port.name.clone(),
                dir: port.dir,
                width,
                signal,
                parts: Vec::new(),
            });
            port_bits.push(bits);
        }

        // Cells and their outputs. Inputs are connected afterwards, when
        // every driver is known.
        let mut pending = Vec::new();
        for instance in flat.cells {
            let kind = CellKind::from_yosys(&instance.kind).ok_or_else(|| {
                let (cell, kind, src) = (
                    instance.name.clone(),
                    instance.kind.clone(),
                    instance.src.clone(),
                );
                match cell::rejection(&instance.kind) {
                    Some(reason) => ElabError::RejectedCell {
                        cell,
                        kind,
                        reason,
                        src,
                    },
                    None => ElabError::UnknownCell { cell, kind, src },
                }
            })?;
            let id = CellId(self.netlist.cells.len() as u32);
            let mut outputs = Vec::new();
            let mut inputs = Vec::new();
            for conn in instance.conns {
                match conn.dir {
                    Some(Dir::Out) => {
                        let driver = Driver::Cell {
                            cell: id,
                            pin: outputs.len(),
                        };
                        let signal = self.add_signal(conn.bits.len() as u32, driver);
                        self.drive(&conn.bits, signal);
                        outputs.push(Pin {
                            port: conn.port,
                            signal,
                        });
                    }
                    Some(Dir::In) => inputs.push(conn),
                    Some(Dir::InOut) | None => {
                        return Err(ElabError::PortDirection {
                            cell: instance.name,
                            port: conn.port,
                        });
                    }
                }
            }
            self.netlist.cells.push(Cell {
                name: instance.name,
                kind,
                params: instance.params,
                inputs: Vec::new(),
                outputs,
                src: instance.src,
            });
            pending.push((id, inputs));
        }

        self.resolve_drivers();

        for (id, inputs) in pending {
            let pins = inputs
                .into_iter()
                .map(|conn| Pin {
                    signal: self.operand(&conn.bits),
                    port: conn.port,
                })
                .collect();
            self.netlist.cells[id.index()].inputs = pins;
        }

        for (port, bits) in self.netlist.ports.iter_mut().zip(&port_bits) {
            port.parts = parts(&self.source, bits);
        }
        self.netlist.nets = flat
            .nets
            .into_iter()
            .map(|net| NamedNet {
                width: net.bits.len() as u32,
                parts: parts(&self.source, &net.bits),
                name: net.name,
                public: net.public,
                init: net.init,
                src: net.src,
            })
            .collect();
        // Initial values are given on named nets; move them onto the
        // signals those nets are made of.
        for net in &self.netlist.nets {
            let Some(init) = &net.init else { continue };
            let mut at = 0;
            for part in &net.parts {
                if let &Part::Signal {
                    signal,
                    offset,
                    width,
                } = part
                {
                    let signal = &mut self.netlist.signals[signal.index()];
                    let value = signal
                        .init
                        .get_or_insert_with(|| Value::filled(signal.width, Bit::X));
                    for bit in (0..width).filter(|bit| at + bit < init.width()) {
                        if init.bit(at + bit).is_known() {
                            value.set_bit(offset + bit, init.bit(at + bit));
                        }
                    }
                }
                at += part.width();
            }
        }
        Ok(self.netlist)
    }

    fn add_signal(&mut self, width: u32, driver: Driver) -> SignalId {
        let id = SignalId(self.netlist.signals.len() as u32);
        self.netlist.signals.push(Signal {
            width,
            driver,
            init: None,
        });
        id
    }

    fn add_cell(
        &mut self,
        kind: CellKind,
        params: BTreeMap<String, Param>,
        inputs: Vec<Pin>,
        width: u32,
    ) -> SignalId {
        let id = CellId(self.netlist.cells.len() as u32);
        let signal = self.add_signal(width, Driver::Cell { cell: id, pin: 0 });
        self.netlist.cells.push(Cell {
            name: format!("$creda${}", id.0),
            kind,
            params,
            inputs,
            outputs: vec![Pin {
                port: "Y".into(),
                signal,
            }],
            src: None,
        });
        signal
    }

    /// Records `signal` as a driver of `bits`.
    fn drive(&mut self, bits: &[BitRef], signal: SignalId) {
        for (offset, bit) in bits.iter().enumerate() {
            if let BitRef::Wire(wire) = *bit {
                self.drivers[wire as usize].push((signal, offset as u32));
            }
        }
    }

    /// Settles where each wire is read from. A wire with one driver reads
    /// it directly. Runs of wires that share the same several drivers get
    /// one resolver cell per run.
    fn resolve_drivers(&mut self) {
        let drivers = std::mem::take(&mut self.drivers);
        let follows = |wire: usize| {
            let (here, before) = (&drivers[wire], &drivers[wire - 1]);
            here.len() == before.len()
                && here
                    .iter()
                    .zip(before)
                    .all(|(h, b)| h.0 == b.0 && h.1 == b.1 + 1)
        };

        let mut wire = 0;
        while wire < drivers.len() {
            match drivers[wire].len() {
                0 => wire += 1,
                1 => {
                    self.source[wire] = Some(drivers[wire][0]);
                    wire += 1;
                }
                _ => {
                    let start = wire;
                    wire += 1;
                    while wire < drivers.len() && follows(wire) {
                        wire += 1;
                    }
                    let width = (wire - start) as u32;
                    let inputs = drivers[start]
                        .iter()
                        .enumerate()
                        .map(|(index, &(signal, offset))| Pin {
                            port: index.to_string(),
                            signal: self.part_signal(&Part::Signal {
                                signal,
                                offset,
                                width,
                            }),
                        })
                        .collect();
                    let resolved = self.add_cell(CellKind::Resolve, BTreeMap::new(), inputs, width);
                    for offset in 0..width {
                        self.source[start + offset as usize] = Some((resolved, offset));
                    }
                    self.netlist.multi_driven_bits += width;
                }
            }
        }
    }

    /// The single signal a cell input reads for `bits`, inserting wiring
    /// cells if `bits` is not already one whole signal.
    fn operand(&mut self, bits: &[BitRef]) -> SignalId {
        for bit in bits {
            if let BitRef::Wire(wire) = *bit
                && self.source[wire as usize].is_none()
                && !std::mem::replace(&mut self.undriven_seen[wire as usize], true)
            {
                self.netlist.undriven_bits += 1;
            }
        }
        let parts = parts(&self.source, bits);
        let signals: Vec<SignalId> = parts.iter().map(|part| self.part_signal(part)).collect();
        match signals[..] {
            [] => self.constant(Value::zeros(0)),
            [only] => only,
            _ => {
                if let Some(&joined) = self.joins.get(&signals) {
                    return joined;
                }
                let inputs = signals
                    .iter()
                    .enumerate()
                    .map(|(index, &signal)| Pin {
                        port: index.to_string(),
                        signal,
                    })
                    .collect();
                let joined =
                    self.add_cell(CellKind::Join, BTreeMap::new(), inputs, bits.len() as u32);
                self.joins.insert(signals, joined);
                joined
            }
        }
    }

    /// A whole signal carrying exactly the bits of `part`.
    fn part_signal(&mut self, part: &Part) -> SignalId {
        match part {
            Part::Const(value) => self.constant(value.clone()),
            &Part::Signal {
                signal,
                offset,
                width,
            } => {
                let source_width = self.netlist.signal(signal).width;
                if offset == 0 && width == source_width {
                    return signal;
                }
                if let Some(&slice) = self.slices.get(&(signal, offset, width)) {
                    return slice;
                }
                let number = |n: u32| Param::Bits(Value::from_u64(32, n.into()));
                let params = BTreeMap::from([
                    ("OFFSET".to_owned(), number(offset)),
                    ("A_WIDTH".to_owned(), number(source_width)),
                    ("Y_WIDTH".to_owned(), number(width)),
                ]);
                let inputs = vec![Pin {
                    port: "A".into(),
                    signal,
                }];
                let slice = self.add_cell(CellKind::Slice, params, inputs, width);
                self.slices.insert((signal, offset, width), slice);
                slice
            }
        }
    }

    fn constant(&mut self, value: Value) -> SignalId {
        if let Some(&signal) = self.consts.get(&value) {
            return signal;
        }
        let signal = self.add_signal(value.width(), Driver::Const(value.clone()));
        self.consts.insert(value, signal);
        signal
    }
}

/// Groups bits into the longest runs that come from one signal in order, or
/// that are constant. A wire nothing drives reads as Z.
fn parts(source: &[Option<(SignalId, u32)>], bits: &[BitRef]) -> Vec<Part> {
    enum Run {
        Signal {
            signal: SignalId,
            offset: u32,
            width: u32,
        },
        Const(Vec<Bit>),
    }
    let mut runs: Vec<Run> = Vec::new();
    for bit in bits {
        let from = match *bit {
            BitRef::Wire(wire) => source[wire as usize].ok_or(Bit::Z),
            BitRef::Const(constant) => Err(constant),
        };
        match (runs.last_mut(), from) {
            (
                Some(Run::Signal {
                    signal,
                    offset,
                    width,
                }),
                Ok((next, at)),
            ) if *signal == next && *offset + *width == at => {
                *width += 1;
            }
            (Some(Run::Const(constants)), Err(constant)) => constants.push(constant),
            (_, Ok((signal, offset))) => runs.push(Run::Signal {
                signal,
                offset,
                width: 1,
            }),
            (_, Err(constant)) => runs.push(Run::Const(vec![constant])),
        }
    }
    runs.into_iter()
        .map(|run| match run {
            Run::Signal {
                signal,
                offset,
                width,
            } => Part::Signal {
                signal,
                offset,
                width,
            },
            Run::Const(constants) => Part::Const(Value::from_bits(constants)),
        })
        .collect()
}
