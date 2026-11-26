//! The event engine: a simple, general simulator that the faster engines
//! are checked against.
//!
//! A cell is evaluated whenever one of its inputs changes. Evaluation is in
//! rounds: every cell due in a round sees the signal values from the start
//! of the round, and their outputs take effect together at its end.
//!
//! Outputs of logic and latches take effect at once, and may cause further
//! rounds. Outputs of flops and memories wait until logic has gone quiet,
//! the way Verilog's nonblocking assignments do. So when a clock edge
//! arrives, every flop it reaches, even through gating logic, captures the
//! data from before the edge.

use std::collections::BTreeMap;
use std::fmt;

use creda_core::cell::Class;
use creda_core::netlist::{Driver, Netlist, Part, SignalId};
use creda_core::{Bit, Value};

use crate::kernel::{Kernel, KernelError, State};

/// What flops, latches and memories hold before anything is stored.
#[derive(Copy, Clone, PartialEq, Eq, Debug, Default)]
pub enum PowerUp {
    /// Unknown, as in real hardware. Finds missing resets.
    #[default]
    X,
    /// Zero wherever the design gives no initial value.
    Zero,
}

#[derive(Copy, Clone, PartialEq, Eq, Debug, Default)]
pub enum Delay {
    /// Outputs follow inputs in the same instant.
    #[default]
    Zero,
    /// Every cell takes one time unit, which shows glitches and logic depth.
    Unit,
}

#[derive(Copy, Clone, PartialEq, Eq, Debug, Default)]
pub struct Options {
    pub power_up: PowerUp,
    pub delay: Delay,
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub enum SimError {
    Kernel {
        cell: String,
        error: KernelError,
    },
    /// Logic that never settles, such as a ring of inverters with no delay.
    Oscillation {
        time: u64,
        cells: Vec<String>,
    },
}

impl fmt::Display for SimError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            SimError::Kernel { cell, error } => write!(f, "cell `{cell}`: {error}"),
            SimError::Oscillation { time, cells } => write!(
                f,
                "the design does not settle at time {time}; still changing: {}",
                cells.join(", ")
            ),
        }
    }
}

impl std::error::Error for SimError {}

/// Rounds allowed in one instant before the design is declared unstable.
const ROUND_LIMIT: u32 = 10_000;

struct SimCell {
    name: String,
    kernel: Kernel,
    state: State,
    inputs: Vec<u32>,
    /// Input values at the last evaluation, for edge detection.
    prev: Vec<Value>,
    output: u32,
    /// True for flops and memories, whose outputs wait for logic to settle.
    deferred: bool,
}

/// Work counters, for judging performance.
#[derive(Copy, Clone, PartialEq, Eq, Debug, Default)]
pub struct Stats {
    pub evaluations: u64,
    pub rounds: u64,
}

pub struct Sim {
    values: Vec<Value>,
    cells: Vec<SimCell>,
    /// For each signal, the cells that read it.
    readers: Vec<Vec<u32>>,
    due: Vec<u32>,
    is_due: Vec<bool>,
    /// Flop and memory outputs waiting for logic to settle.
    deferred: Vec<(u32, Value)>,
    /// Output changes waiting for their time, in unit delay mode.
    scheduled: BTreeMap<u64, Vec<(u32, Value)>>,
    time: u64,
    delay: Delay,
    stats: Stats,
}

impl Sim {
    /// Builds a simulator at power-up. Nothing is evaluated until the first
    /// [`Sim::settle`], so inputs can be given their starting values first.
    pub fn new(netlist: &Netlist, options: Options) -> Result<Sim, SimError> {
        let mut values: Vec<Value> = netlist
            .signals
            .iter()
            .map(|signal| match &signal.driver {
                Driver::Const(value) => value.clone(),
                _ => Value::filled(signal.width, Bit::X),
            })
            .collect();
        let mut readers = vec![Vec::new(); netlist.signals.len()];
        let mut cells = Vec::with_capacity(netlist.cells.len());

        for (index, cell) in netlist.cells.iter().enumerate() {
            let kernel = Kernel::for_cell(netlist, cell).map_err(|error| SimError::Kernel {
                cell: cell.name.clone(),
                error,
            })?;
            let signal = |port: &str| {
                let pin = cell
                    .inputs
                    .iter()
                    .chain(&cell.outputs)
                    .find(|pin| pin.port == port);
                pin.expect("the kernel checked its ports").signal.0
            };
            let inputs: Vec<u32> = kernel.inputs().iter().map(|port| signal(port)).collect();
            let output = signal(kernel.output());
            for &input in &inputs {
                if !readers[input as usize].contains(&(index as u32)) {
                    readers[input as usize].push(index as u32);
                }
            }
            let mut state = kernel.init();
            if options.power_up == PowerUp::Zero {
                state.zero_unknowns();
            }
            // A stateful cell shows its stored value from the start.
            match &state {
                State::None => {}
                State::Q(q) => values[output as usize] = q.clone(),
                State::Memory(memory) => values[output as usize] = memory.rd_data.clone(),
            }
            // Before time zero every input was unknown, as in Verilog.
            let prev = inputs
                .iter()
                .map(|&input| Value::filled(netlist.signals[input as usize].width, Bit::X))
                .collect();
            cells.push(SimCell {
                name: cell.name.clone(),
                deferred: matches!(cell.kind.class(), Class::Flop | Class::Memory),
                kernel,
                state,
                inputs,
                prev,
                output,
            });
        }

        let count = cells.len();
        Ok(Sim {
            values,
            cells,
            readers,
            due: (0..count as u32).collect(),
            is_due: vec![true; count],
            deferred: Vec::new(),
            scheduled: BTreeMap::new(),
            time: 0,
            delay: options.delay,
            stats: Stats::default(),
        })
    }

    pub fn time(&self) -> u64 {
        self.time
    }

    pub fn stats(&self) -> Stats {
        self.stats
    }

    pub fn peek(&self, signal: SignalId) -> &Value {
        &self.values[signal.index()]
    }

    /// The value of a named net or port, assembled from its parts.
    pub fn read(&self, parts: &[Part]) -> Value {
        let pieces: Vec<Value> = parts
            .iter()
            .map(|part| match part {
                Part::Const(value) => value.clone(),
                &Part::Signal {
                    signal,
                    offset,
                    width,
                } => self.peek(signal).slice(offset, width),
            })
            .collect();
        Value::concat(&pieces)
    }

    /// Sets a top level input. Takes effect at the next [`Sim::settle`].
    pub fn poke(&mut self, signal: SignalId, value: Value) {
        assert_eq!(
            value.width(),
            self.values[signal.index()].width(),
            "poke with a value of the wrong width"
        );
        self.change(signal.0, value);
    }

    fn change(&mut self, signal: u32, value: Value) {
        if self.values[signal as usize] == value {
            return;
        }
        self.values[signal as usize] = value;
        for &reader in &self.readers[signal as usize] {
            if !std::mem::replace(&mut self.is_due[reader as usize], true) {
                self.due.push(reader);
            }
        }
    }

    /// Evaluates until nothing more changes at the current time.
    pub fn settle(&mut self) -> Result<(), SimError> {
        let mut rounds = 0;
        loop {
            while !self.due.is_empty() {
                rounds += 1;
                if rounds > ROUND_LIMIT {
                    let cells = self
                        .due
                        .iter()
                        .take(5)
                        .map(|&cell| self.cells[cell as usize].name.clone());
                    return Err(SimError::Oscillation {
                        time: self.time,
                        cells: cells.collect(),
                    });
                }
                self.stats.rounds += 1;
                let mut immediate = Vec::new();
                for index in std::mem::take(&mut self.due) {
                    self.is_due[index as usize] = false;
                    self.stats.evaluations += 1;
                    let cell = &mut self.cells[index as usize];
                    let now: Vec<Value> = cell
                        .inputs
                        .iter()
                        .map(|&input| self.values[input as usize].clone())
                        .collect();
                    let output = cell.kernel.step(
                        &cell.prev.iter().collect::<Vec<_>>(),
                        &now.iter().collect::<Vec<_>>(),
                        &mut cell.state,
                    );
                    cell.prev = now;
                    if cell.deferred {
                        self.deferred.push((cell.output, output));
                    } else {
                        immediate.push((cell.output, output));
                    }
                }
                match self.delay {
                    Delay::Zero => {
                        for (signal, value) in immediate {
                            self.change(signal, value);
                        }
                    }
                    Delay::Unit => {
                        // With a delay on every cell there is nothing to
                        // wait for: all outputs appear one unit later.
                        let later = self.scheduled.entry(self.time + 1).or_default();
                        later.extend(immediate);
                        later.append(&mut self.deferred);
                    }
                }
            }
            if self.deferred.is_empty() {
                return Ok(());
            }
            for (signal, value) in std::mem::take(&mut self.deferred) {
                self.change(signal, value);
            }
        }
    }

    /// Moves time forward to `time`, settling at every instant on the way
    /// at which something is scheduled, and finally at `time` itself.
    pub fn advance(&mut self, time: u64) -> Result<(), SimError> {
        assert!(time >= self.time, "time cannot go backwards");
        self.settle()?;
        while let Some(entry) = self.scheduled.first_entry() {
            if *entry.key() > time {
                break;
            }
            let (at, changes) = entry.remove_entry();
            self.time = at;
            for (signal, value) in changes {
                self.change(signal, value);
            }
            self.settle()?;
        }
        self.time = time;
        Ok(())
    }

    /// The next instant at which a scheduled change takes effect. Always
    /// `None` with zero delay, where nothing is ever scheduled.
    pub fn next_scheduled(&self) -> Option<u64> {
        self.scheduled.keys().next().copied()
    }

    /// True if nothing is waiting to happen, now or later.
    pub fn is_quiet(&self) -> bool {
        self.due.is_empty() && self.deferred.is_empty() && self.scheduled.is_empty()
    }
}
