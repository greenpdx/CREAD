//! The simulation engines.
//!
//! Both engines share one model of time. Within an instant:
//!
//! 1. Logic and latches are evaluated until they go quiet.
//! 2. Then every flop and memory with a changed input is evaluated, all
//!    seeing the same settled values, and their outputs change together.
//! 3. If that changed anything, back to 1.
//!
//! So on a clock edge every flop captures the data from before the edge,
//! including flops behind clock gating, and a flop clocked from another
//! flop's output sees the settled result of the edge that moved it.
//!
//! The engines differ only in step 1. The **event** engine works in
//! rounds: every cell due in a round sees the values from the start of
//! the round, and their outputs take effect together at its end. It is
//! simple and is the reference. The **level** engine evaluates logic once,
//! in an order in which every cell comes after the cells that feed it;
//! only cells in a loop are repeated until stable. It does less work.
//!
//! They agree unless a latch's enable, set or clear is driven by logic
//! that glitches within an instant, where the event engine's latch may
//! capture during the glitch.
//!
//! Wiring is not logic. The slices and joins that elaboration inserts, and
//! buffers, are evaluated the moment an input of theirs changes, so they
//! take no round and no time, and a reader never sees a word assembled
//! from a mix of old and new bits.
//!
//! With unit delay there is no settling: every cell answers one time unit
//! after its inputs change. Only the event engine does that.

use std::collections::BTreeMap;
use std::fmt;

use creda_core::analyze::comb_order;
use creda_core::cell::{CellKind, Class};
use creda_core::netlist::{Driver, Netlist, Part, SignalId};
use creda_core::{Bit, Value};

use crate::fast::{FastSim, FastSnapshot};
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
pub enum Engine {
    /// Evaluates logic in rounds. Handles every delay model.
    #[default]
    Event,
    /// Evaluates logic once, in dependency order. Zero delay only.
    Level,
    /// The level engine's order on compiled operations and a flat array
    /// of values. Zero delay only. Checked against the other two.
    Fast,
}

#[derive(Copy, Clone, PartialEq, Eq, Debug, Default)]
pub struct Options {
    pub engine: Engine,
    pub power_up: PowerUp,
    pub delay: Delay,
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub enum SimError {
    Kernel {
        cell: String,
        error: KernelError,
    },
    /// A design that never settles, such as a ring of inverters with no
    /// delay.
    Oscillation {
        time: u64,
        cells: Vec<String>,
    },
    /// A combination of options that no engine provides.
    Unsupported(&'static str),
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
            SimError::Unsupported(what) => f.write_str(what),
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
    /// True for flops and memories, which wait for logic to settle.
    stateful: bool,
    /// True for cells that only rearrange bits.
    wiring: bool,
}

/// Work counters, for judging performance.
#[derive(Copy, Clone, PartialEq, Eq, Debug, Default)]
pub struct Stats {
    /// Cell evaluations.
    pub evaluations: u64,
    /// Rounds of logic, passes over the logic, and flop phases.
    pub rounds: u64,
    /// Evaluations the fast engine handed to a reference kernel.
    pub slow: u64,
}

/// Everything about a simulation that changes as it runs, at one moment.
/// Restoring it puts the simulation back exactly there: what follows is
/// the same, bit for bit, as if it had never moved on.
///
/// A snapshot belongs to the design and options it was taken with.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Snapshot {
    time: u64,
    values: Vec<Value>,
    /// Per cell: what it stores, and its inputs when last evaluated.
    cells: Vec<(State, Vec<Value>)>,
    due_logic: Vec<u32>,
    due_state: Vec<u32>,
    is_due: Vec<bool>,
    scheduled: BTreeMap<u64, Vec<(u32, Value)>>,
    /// Set, and everything else empty, for the fast engine.
    fast: Option<FastSnapshot>,
}

pub struct Sim {
    values: Vec<Value>,
    cells: Vec<SimCell>,
    /// For each signal, the cells that read it.
    readers: Vec<Vec<u32>>,
    /// Logic and latches waiting to be evaluated. Only the event engine
    /// uses the list; the level engine goes by `is_due` alone.
    due_logic: Vec<u32>,
    /// Flops and memories waiting to be evaluated.
    due_state: Vec<u32>,
    is_due: Vec<bool>,
    /// The level engine's evaluation order: groups of cells, and whether
    /// each group is a loop.
    order: Vec<(Vec<u32>, bool)>,
    /// Output changes waiting for their time, in unit delay mode.
    scheduled: BTreeMap<u64, Vec<(u32, Value)>>,
    time: u64,
    engine: Engine,
    delay: Delay,
    stats: Stats,
    /// The fast engine, when that is the one chosen. Everything above is
    /// then unused.
    fast: Option<Box<FastSim>>,
}

impl Sim {
    /// Builds a simulator at power-up. Nothing is evaluated until the first
    /// [`Sim::settle`], so inputs can be given their starting values first.
    pub fn new(netlist: &Netlist, options: Options) -> Result<Sim, SimError> {
        if options.engine != Engine::Event && options.delay != Delay::Zero {
            return Err(SimError::Unsupported(
                "only the event engine has a delay model",
            ));
        }
        if options.engine == Engine::Fast {
            return Ok(Sim {
                values: Vec::new(),
                cells: Vec::new(),
                readers: Vec::new(),
                due_logic: Vec::new(),
                due_state: Vec::new(),
                is_due: Vec::new(),
                order: Vec::new(),
                scheduled: BTreeMap::new(),
                time: 0,
                engine: options.engine,
                delay: options.delay,
                stats: Stats::default(),
                fast: Some(Box::new(FastSim::new(netlist, options)?)),
            });
        }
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
            // A flop or latch starts with the value the design declares.
            if let (State::Q(q), Some(init)) = (&mut state, &netlist.signals[output as usize].init)
            {
                for bit in (0..q.width()).filter(|&bit| init.bit(bit).is_known()) {
                    q.set_bit(bit, init.bit(bit));
                }
            }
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
                stateful: matches!(cell.kind.class(), Class::Flop | Class::Memory),
                wiring: matches!(
                    cell.kind,
                    CellKind::Slice | CellKind::Concat | CellKind::Join | CellKind::Buf
                ),
                kernel,
                state,
                inputs,
                prev,
                output,
            });
        }

        let order = match options.engine {
            Engine::Event | Engine::Fast => Vec::new(),
            Engine::Level => comb_order(netlist)
                .into_iter()
                .map(|group| {
                    (
                        group.cells.iter().map(|cell| cell.0).collect(),
                        group.looped,
                    )
                })
                .collect(),
        };
        // Everything but wiring is evaluated once at time zero. The level
        // engine finds its logic by the `is_due` flags and keeps no list.
        let is_due: Vec<bool> = cells.iter().map(|cell: &SimCell| !cell.wiring).collect();
        let waiting = |stateful: bool| -> Vec<u32> {
            let cells = cells.iter().enumerate();
            let chosen = cells.filter(|(_, cell)| !cell.wiring && cell.stateful == stateful);
            chosen.map(|(index, _)| index as u32).collect()
        };
        let due_state = waiting(true);
        let due_logic = if options.engine == Engine::Event {
            waiting(false)
        } else {
            Vec::new()
        };
        let wiring: Vec<u32> = (0..cells.len() as u32)
            .filter(|&cell| cells[cell as usize].wiring)
            .collect();
        let mut sim = Sim {
            values,
            is_due,
            cells,
            readers,
            due_logic,
            due_state,
            order,
            scheduled: BTreeMap::new(),
            time: 0,
            engine: options.engine,
            delay: options.delay,
            stats: Stats::default(),
            fast: None,
        };
        // Wiring is always up to date, starting now. A change passes
        // straight on through any wiring that reads it.
        for cell in wiring {
            let (output, value) = sim.evaluate(cell);
            sim.change(output, value);
        }
        Ok(sim)
    }

    pub fn time(&self) -> u64 {
        if let Some(fast) = &self.fast {
            return fast.time();
        }
        self.time
    }

    pub fn stats(&self) -> Stats {
        if let Some(fast) = &self.fast {
            return fast.stats();
        }
        self.stats
    }

    pub fn peek(&self, signal: SignalId) -> Value {
        if let Some(fast) = &self.fast {
            return fast.peek(signal);
        }
        self.values[signal.index()].clone()
    }

    /// The two planes of a signal of at most 64 bits, without building a
    /// value: the bits, and which of them are unknown.
    pub fn peek_word(&self, signal: SignalId) -> (u64, u64) {
        if let Some(fast) = &self.fast {
            return fast.peek_word(signal);
        }
        let value = &self.values[signal.index()];
        assert!(
            value.width() <= 64,
            "peek_word on a signal wider than 64 bits"
        );
        (
            value.a_words().first().copied().unwrap_or(0),
            value.b_words().first().copied().unwrap_or(0),
        )
    }

    /// Sets a top level input of at most 64 bits from its two planes.
    pub fn poke_word(&mut self, signal: SignalId, a: u64, b: u64) {
        if let Some(fast) = &mut self.fast {
            return fast.poke_word(signal, a, b);
        }
        let width = self.values[signal.index()].width();
        assert!(width <= 64, "poke_word on a signal wider than 64 bits");
        let count = usize::from(width > 0);
        self.poke(
            signal,
            Value::from_planes(width, vec![a; count], vec![b; count]),
        );
    }

    /// The words of a memory as they stand: `cell` its place in the
    /// netlist's cells. None if that cell is not a memory.
    pub fn memory(&self, cell: usize) -> Option<&[Value]> {
        let state = match &self.fast {
            Some(fast) => fast.state(cell)?,
            None => &self.cells.get(cell)?.state,
        };
        match state {
            State::Memory(memory) => Some(&memory.words),
            _ => None,
        }
    }

    /// Sets a word of a memory, as a testbench does through the design's
    /// hierarchy: the word at `index` from 0, whatever the memory's
    /// offset. A read port with no clock shows it at the next
    /// [`Sim::settle`]; one with a clock, at its next edge. Refused if the
    /// cell is not a memory, the word is past its end, or the value is not
    /// as wide as a word.
    pub fn set_memory_word(
        &mut self,
        cell: usize,
        index: usize,
        value: Value,
    ) -> Result<(), String> {
        if let Some(fast) = &mut self.fast {
            return fast.set_memory_word(cell, index, value);
        }
        let Some(each) = self.cells.get_mut(cell) else {
            return Err(format!("there is no cell {cell}"));
        };
        let State::Memory(memory) = &mut each.state else {
            return Err(format!("`{}` is not a memory", each.name));
        };
        set_word(&mut memory.words, index, value, &each.name)?;
        if !std::mem::replace(&mut self.is_due[cell], true) {
            self.due_state.push(cell as u32);
        }
        Ok(())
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
        if let Some(fast) = &mut self.fast {
            return fast.poke(signal, value);
        }
        assert_eq!(
            value.width(),
            self.values[signal.index()].width(),
            "poke with a value of the wrong width"
        );
        self.change(signal.0, value);
    }

    fn change(&mut self, signal: u32, value: Value) {
        self.change_through(signal, value, 0);
    }

    /// Changes a signal and marks its readers as due. Wiring that reads it
    /// is evaluated here and now, `depth` cells of wiring deep.
    fn change_through(&mut self, signal: u32, value: Value, depth: u32) {
        /// Wiring this deep is taken to be a loop, and left to the rounds.
        const WIRING_DEPTH: u32 = 64;
        if self.values[signal as usize] == value {
            return;
        }
        self.values[signal as usize] = value;
        for position in 0..self.readers[signal as usize].len() {
            let reader = self.readers[signal as usize][position];
            if self.cells[reader as usize].wiring && depth < WIRING_DEPTH {
                let (output, value) = self.evaluate(reader);
                self.change_through(output, value, depth + 1);
                continue;
            }
            if std::mem::replace(&mut self.is_due[reader as usize], true) {
                continue;
            }
            if self.cells[reader as usize].stateful {
                self.due_state.push(reader);
            } else if self.engine == Engine::Event {
                self.due_logic.push(reader);
            }
        }
    }

    /// Evaluates one cell and returns its output signal and value.
    fn evaluate(&mut self, index: u32) -> (u32, Value) {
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
        (cell.output, output)
    }

    /// Evaluates a batch of cells, all seeing the values from before the
    /// batch, then applies their outputs together.
    fn evaluate_together(&mut self, batch: Vec<u32>) {
        let outputs: Vec<(u32, Value)> =
            batch.into_iter().map(|cell| self.evaluate(cell)).collect();
        for (signal, value) in outputs {
            self.change(signal, value);
        }
    }

    /// Counts one more round in this instant. Fails, naming some of the
    /// `busy` cells, if the design is not settling.
    fn round(&mut self, rounds: &mut u32, busy: &[u32]) -> Result<(), SimError> {
        *rounds += 1;
        self.stats.rounds += 1;
        if *rounds <= ROUND_LIMIT {
            return Ok(());
        }
        let name = |&cell: &u32| self.cells[cell as usize].name.clone();
        Err(SimError::Oscillation {
            time: self.time,
            cells: busy.iter().take(5).map(name).collect(),
        })
    }

    /// Evaluates until nothing more changes at the current time.
    pub fn settle(&mut self) -> Result<(), SimError> {
        if let Some(fast) = &mut self.fast {
            return fast.settle();
        }
        if self.delay == Delay::Unit {
            // Every cell answers one unit later; nothing settles now.
            let mut batch = std::mem::take(&mut self.due_logic);
            batch.append(&mut self.due_state);
            if !batch.is_empty() {
                self.stats.rounds += 1;
                let outputs: Vec<(u32, Value)> =
                    batch.into_iter().map(|cell| self.evaluate(cell)).collect();
                self.scheduled
                    .entry(self.time + 1)
                    .or_default()
                    .extend(outputs);
            }
            return Ok(());
        }

        let mut rounds = 0;
        loop {
            match self.engine {
                Engine::Event => {
                    while !self.due_logic.is_empty() {
                        let batch = std::mem::take(&mut self.due_logic);
                        self.round(&mut rounds, &batch)?;
                        self.evaluate_together(batch);
                    }
                }
                Engine::Level => self.logic_pass(&mut rounds)?,
                Engine::Fast => unreachable!("the fast engine was handed the work above"),
            }
            if self.due_state.is_empty() {
                return Ok(());
            }
            let batch = std::mem::take(&mut self.due_state);
            self.round(&mut rounds, &batch)?;
            self.evaluate_together(batch);
        }
    }

    /// One pass over the logic in dependency order.
    fn logic_pass(&mut self, rounds: &mut u32) -> Result<(), SimError> {
        let order = std::mem::take(&mut self.order);
        let result = self.logic_pass_over(&order, rounds);
        self.order = order;
        result
    }

    fn logic_pass_over(
        &mut self,
        order: &[(Vec<u32>, bool)],
        rounds: &mut u32,
    ) -> Result<(), SimError> {
        self.round(rounds, &[])?;
        for (cells, looped) in order {
            if !looped {
                if self.is_due[cells[0] as usize] {
                    let (signal, value) = self.evaluate(cells[0]);
                    self.change(signal, value);
                }
                continue;
            }
            // A loop is evaluated in rounds until it is stable.
            loop {
                let batch: Vec<u32> = cells
                    .iter()
                    .copied()
                    .filter(|&cell| self.is_due[cell as usize])
                    .collect();
                if batch.is_empty() {
                    break;
                }
                self.round(rounds, &batch)?;
                self.evaluate_together(batch);
            }
        }
        Ok(())
    }

    /// Records the simulation's whole state. The work counters are not
    /// part of it.
    pub fn snapshot(&self) -> Snapshot {
        if let Some(fast) = &self.fast {
            return Snapshot {
                time: fast.time(),
                values: Vec::new(),
                cells: Vec::new(),
                due_logic: Vec::new(),
                due_state: Vec::new(),
                is_due: Vec::new(),
                scheduled: BTreeMap::new(),
                fast: Some(fast.snapshot()),
            };
        }
        Snapshot {
            time: self.time,
            values: self.values.clone(),
            cells: self
                .cells
                .iter()
                .map(|cell| (cell.state.clone(), cell.prev.clone()))
                .collect(),
            due_logic: self.due_logic.clone(),
            due_state: self.due_state.clone(),
            is_due: self.is_due.clone(),
            scheduled: self.scheduled.clone(),
            fast: None,
        }
    }

    /// Returns to a recorded state. Fails if the snapshot was taken from a
    /// different design.
    pub fn restore(&mut self, snapshot: &Snapshot) -> Result<(), SimError> {
        let different = SimError::Unsupported("the snapshot was taken from a different design");
        match (&mut self.fast, &snapshot.fast) {
            (Some(fast), Some(snapshot)) => return fast.restore(snapshot),
            (None, None) => {}
            _ => return Err(different),
        }
        let same_design = snapshot.cells.len() == self.cells.len()
            && snapshot.values.len() == self.values.len()
            && snapshot
                .values
                .iter()
                .zip(&self.values)
                .all(|(a, b)| a.width() == b.width());
        if !same_design {
            return Err(SimError::Unsupported(
                "the snapshot was taken from a different design",
            ));
        }
        self.time = snapshot.time;
        self.values.clone_from(&snapshot.values);
        for (cell, (state, prev)) in self.cells.iter_mut().zip(&snapshot.cells) {
            cell.state.clone_from(state);
            cell.prev.clone_from(prev);
        }
        self.due_logic.clone_from(&snapshot.due_logic);
        self.due_state.clone_from(&snapshot.due_state);
        self.is_due.clone_from(&snapshot.is_due);
        self.scheduled.clone_from(&snapshot.scheduled);
        Ok(())
    }

    /// Moves time forward to `time`, settling at every instant on the way
    /// at which something is scheduled, and finally at `time` itself.
    pub fn advance(&mut self, time: u64) -> Result<(), SimError> {
        if let Some(fast) = &mut self.fast {
            return fast.advance(time);
        }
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
        if let Some(fast) = &self.fast {
            return fast.is_quiet();
        }
        self.due_logic.is_empty() && self.due_state.is_empty() && self.scheduled.is_empty()
    }
}

/// A word of a memory set, if it is one of its words and as wide.
pub(crate) fn set_word(
    words: &mut [Value],
    index: usize,
    value: Value,
    name: &str,
) -> Result<(), String> {
    let size = words.len();
    let Some(word) = words.get_mut(index) else {
        return Err(format!("`{name}` has {size} words, not a word {index}"));
    };
    if word.width() != value.width() {
        return Err(format!(
            "a word of `{name}` is {} bits, not {}",
            word.width(),
            value.width()
        ));
    }
    *word = value;
    Ok(())
}
