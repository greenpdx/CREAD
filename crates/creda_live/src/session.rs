//! The session: a project's top module in the simulator, with what
//! drives each input and the log of what was done.

use creda_core::cell::CellKind;
use creda_core::elab::elaborate;
use creda_core::ir::{Dir, Param};
use std::collections::HashMap;

use creda_core::netlist::{NamedNet, Netlist, Part, SignalId};
use creda_core::value::Value;
use creda_schem::model::Id;
use creda_schem::{Project, lower};
use creda_sim::{Engine, Options, PowerUp, Sim};

use crate::bench::{Bench, Step, Unsized, What, parse_value};
use crate::history::{Column, History};

/// What an input of the top module is driven by.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum Drive {
    /// A value, until it is given another.
    Value(Value),
    /// A clock: low when it was made one, at `since`, rising half a
    /// period later, and so on.
    Clock { period: u64, since: u64 },
}

/// An input of the top module.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Input {
    /// The ID of its port in the drawing.
    pub id: Id,
    pub name: String,
    pub width: u32,
    pub drive: Drive,
    signal: SignalId,
}

/// A port or net of the top module, or of an instance at any level
/// below it, and where the simulator has it.
/// A memory of the design: see [`Session::memories`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Memory {
    pub name: String,
    /// Its place in the netlist's cells.
    pub cell: usize,
    pub size: u32,
    pub width: u32,
    /// The index of its first word, as its Verilog declares it.
    pub first: i64,
}

#[derive(Clone, Debug)]
pub struct Signal {
    /// Its ID in the drawing of its module.
    pub id: Id,
    /// Its name by the way to it: the names of the instances from the
    /// top, joined by dots, and then its own, as `big.calc.sum`.
    pub name: String,
    pub width: u32,
    /// The IDs of the instances from the top down to the one it is in.
    /// Empty for the top module's own.
    pub path: Vec<Id>,
    /// Which history it has. A port of an instance is the same bits as
    /// the net it is on outside, and the two share one.
    track: usize,
    parts: Vec<Part>,
}

/// What names a signal among all of a session's: the IDs of its path
/// and its own, joined by `/`. For one of the top module it is its ID.
pub fn key(path: &[Id], id: &str) -> String {
    let mut key = String::new();
    for step in path {
        key.push_str(step);
        key.push('/');
    }
    key.push_str(id);
    key
}

impl Signal {
    /// Which history it has: what [`History`] calls its signal.
    pub fn track(&self) -> usize {
        self.track
    }

    /// See [`key`].
    pub fn key(&self) -> String {
        key(&self.path, &self.id)
    }
}

/// The bits of one or more signals that are the same bits: what is
/// looked at after each instant, and has one history.
struct Track {
    width: u32,
    parts: Vec<Part>,
    /// The signals that are these bits, by number.
    signals: Vec<usize>,
}

pub struct Session {
    netlist: Netlist,
    /// Every public net of the netlist by its name, Verilog blocks' own
    /// wires among them: their places in `netlist.nets`.
    nets: HashMap<String, usize>,
    sim: Sim,
    power_up: PowerUp,
    time: u64,
    inputs: Vec<Input>,
    signals: Vec<Signal>,
    tracks: Vec<Track>,
    /// For each track, which input it is, if it is one.
    input_of: Vec<Option<usize>>,
    log: Vec<Step>,
    /// By track.
    history: History,
    /// What a testbench watched of its own, its wires and regs by name
    /// and width, and their history: a run of it has them, and they go
    /// when the run is played again or from time zero.
    watched: Vec<(String, u32)>,
    watch_history: History,
    /// The values last recorded, of the tracks that are not looked at
    /// quickly.
    last: Vec<Value>,
    /// For each track that is the whole of one signal of the simulator
    /// of at most 64 bits: that signal. Such a signal is looked at
    /// without a value being built.
    quick: Vec<Option<SignalId>>,
    /// What each of those was when last looked at: its two planes.
    seen: Vec<(u64, u64)>,
}

/// The level of a clock at a time, and the time of its next edge.
fn clock(period: u64, since: u64, time: u64) -> (u64, u64) {
    let half = period / 2;
    let edges = (time - since) / half;
    (edges % 2, since + (edges + 1) * half)
}

impl Session {
    /// Starts a simulation of a project's top module at time zero. Every
    /// input is zero until it is given something else. Fails with the
    /// reason if the project is not a circuit.
    pub fn new(project: &Project, power_up: PowerUp) -> Result<Session, String> {
        let design = lower(project).map_err(|error| error.to_string())?;
        let netlist = elaborate(&design).map_err(|error| error.to_string())?;
        let top = project
            .modules
            .get(&project.top)
            .ok_or_else(|| format!("there is no module `{}`", project.top))?;

        // Every port and net of the drawing, at every level, is in the
        // netlist under the names of the instances on the way to it.
        let named: HashMap<&str, &NamedNet> = netlist
            .nets
            .iter()
            .filter(|net| net.public)
            .map(|net| (net.name.as_str(), net))
            .collect();
        let mut signals = Vec::new();
        let mut tracks: Vec<Track> = Vec::new();
        let mut track_of: HashMap<String, usize> = HashMap::new();
        let mut levels = vec![(top, String::new(), Vec::new())];
        while let Some((module, prefix, path)) = levels.pop() {
            let ports = module
                .ports
                .iter()
                .map(|port| (port.id.clone(), port.name.clone()));
            let nets = module
                .nets
                .iter()
                .map(|net| (net.id.clone(), net.name.clone()));
            // A state machine's state is a signal too.
            let state = module.fsm.iter().map(|_| {
                let name = creda_schem::fsm::state_name(module).to_owned();
                (creda_schem::fsm::STATE.to_owned(), name)
            });
            for (id, name) in ports.chain(nets).chain(state) {
                let name = format!("{prefix}{name}");
                let net = named
                    .get(name.as_str())
                    .ok_or_else(|| format!("`{name}` is drawn but is not in the circuit"))?;
                // Signals that are the same bits share a track.
                let track = *track_of
                    .entry(format!("{:?}", net.parts))
                    .or_insert_with(|| {
                        tracks.push(Track {
                            width: net.width,
                            parts: net.parts.clone(),
                            signals: Vec::new(),
                        });
                        tracks.len() - 1
                    });
                tracks[track].signals.push(signals.len());
                signals.push(Signal {
                    id: id.clone(),
                    name,
                    width: net.width,
                    path: path.clone(),
                    track,
                    parts: net.parts.clone(),
                });
            }
            // The instances of other modules, the first of them next.
            let inside = module.instances.iter().rev().filter_map(|instance| {
                let module = project.modules.get(&instance.of)?;
                let mut path = path.clone();
                path.push(instance.id.clone());
                Some((module, format!("{prefix}{}.", instance.name), path))
            });
            levels.extend(inside);
        }
        let mut inputs = Vec::new();
        for port in top
            .ports
            .iter()
            .filter(|port| port.dir == creda_schem::model::Dir::In)
        {
            let found = netlist
                .ports
                .iter()
                .find(|each| each.name == port.name && each.dir == Dir::In);
            let Some((signal, width)) = found.and_then(|each| Some((each.signal?, each.width)))
            else {
                return Err(format!("the input `{}` is not in the circuit", port.name));
            };
            inputs.push(Input {
                id: port.id.clone(),
                name: port.name.clone(),
                width,
                drive: Drive::Value(Value::zeros(width)),
                signal,
            });
        }
        let sim = Session::start(&netlist, power_up, &inputs)?;
        // A track is an input if the top module's port for it is one
        // of its signals.
        let input_of = tracks
            .iter()
            .map(|track| {
                let ports = track.signals.iter().map(|number| &signals[*number]);
                let mut tops = ports.filter(|signal| signal.path.is_empty());
                tops.find_map(|signal| inputs.iter().position(|input| input.id == signal.id))
            })
            .collect();
        let quick = tracks
            .iter()
            .map(|signal| match signal.parts[..] {
                [
                    Part::Signal {
                        signal,
                        offset: 0,
                        width,
                    },
                ] if width <= 64 && width == netlist.signal(signal).width => Some(signal),
                _ => None,
            })
            .collect();
        let nets = netlist
            .nets
            .iter()
            .enumerate()
            .filter(|(_, net)| net.public)
            .map(|(at, net)| (net.name.clone(), at))
            .collect();
        let mut session = Session {
            nets,
            netlist,
            sim,
            power_up,
            time: 0,
            inputs,
            signals,
            tracks,
            input_of,
            log: Vec::new(),
            history: History::new([]),
            watched: Vec::new(),
            watch_history: History::new([]),
            last: Vec::new(),
            quick,
            seen: Vec::new(),
        };
        session.begin_history();
        Ok(session)
    }

    /// Starts the history at time zero, with what every signal is.
    fn begin_history(&mut self) {
        let cap = self.history.cap();
        self.history = History::new(self.tracks.iter().map(|track| track.width));
        self.history.set_cap(cap);
        self.last = self
            .tracks
            .iter()
            .map(|track| self.sim.read(&track.parts))
            .collect();
        self.seen = (0..self.tracks.len())
            .map(|number| self.planes(number).unwrap_or_default())
            .collect();
        for (number, value) in self.last.iter().enumerate() {
            match self.input_of[number].map(|input| &self.inputs[input].drive) {
                Some(Drive::Clock { period, .. }) => self.history.clock(number, 0, *period),
                _ => self.history.record(number, 0, value),
            }
        }
    }

    /// The two planes now of a track that can be looked at quickly.
    fn planes(&self, number: usize) -> Option<(u64, u64)> {
        Some(self.sim.peek_word(self.quick[number]?))
    }

    /// Records what has changed since it was last asked. A clock is not
    /// recorded: its period gives every edge.
    fn note(&mut self) {
        for number in 0..self.tracks.len() {
            let clocked = self.input_of[number]
                .is_some_and(|input| matches!(self.inputs[input].drive, Drive::Clock { .. }));
            if clocked {
                continue;
            }
            // Most signals have not changed, and most can be seen not
            // to have without a value being built.
            if let Some(planes) = self.planes(number) {
                if planes != self.seen[number] {
                    self.seen[number] = planes;
                    self.history
                        .record_word(number, self.time, planes.0, planes.1);
                }
                continue;
            }
            let value = self.sim.read(&self.tracks[number].parts);
            if value != self.last[number] {
                self.history.record(number, self.time, &value);
                self.last[number] = value;
            }
        }
    }

    /// What was at every time of the run so far, kept by track: see
    /// [`Session::value_at`] and [`Session::window`] for a signal's.
    pub fn history(&self) -> &History {
        &self.history
    }

    /// How many histories there are: fewer than signals, where signals
    /// are the same bits.
    pub fn tracks(&self) -> usize {
        self.tracks.len()
    }

    /// The signals that have a track's history, by number: more than
    /// one where they are the same bits.
    pub fn signals_of(&self, track: usize) -> &[usize] {
        &self.tracks[track].signals
    }

    /// What a signal was at a time, if the history reaches back to it.
    pub fn value_at(&self, number: usize, time: u64) -> Option<Value> {
        self.history.value_at(self.signals[number].track, time)
    }

    /// What every signal was at a time.
    pub fn values_at(&self, time: u64) -> Vec<Option<Value>> {
        let tracks = self.history.values_at(time);
        let signals = self.signals.iter();
        signals.map(|signal| tracks[signal.track].clone()).collect()
    }

    /// A window of a signal's history in columns: see
    /// [`History::window`].
    pub fn window(&self, number: usize, from: u64, to: u64, columns: usize) -> Vec<Column> {
        let track = self.signals[number].track;
        self.history.window(track, from, to, columns)
    }

    /// The number of the signal with this key, if there is one: see
    /// [`key`].
    /// Starts keeping what a testbench watches of its own: these, by name
    /// and width, from now. What it watched before goes.
    pub fn watch(&mut self, watched: Vec<(String, u32)>) {
        self.watch_history = History::new(watched.iter().map(|(_, width)| *width));
        self.watched = watched;
    }

    pub fn unwatch(&mut self) {
        self.watch(Vec::new());
    }

    /// What the testbench watches, by name and width.
    pub fn watched(&self) -> &[(String, u32)] {
        &self.watched
    }

    /// One of those has `value` from `time` on. Times come in order.
    pub fn record_watched(&mut self, number: usize, time: u64, value: &Value) {
        self.watch_history.record(number, time, value);
        self.watch_history.reach(time);
    }

    /// Where the watched history ends: the time the testbench stopped.
    pub fn end_watch(&mut self, time: u64) {
        self.watch_history.reach(time);
    }

    /// The watched history, for a waveform.
    pub fn watch_history(&self) -> &History {
        &self.watch_history
    }

    pub fn find(&self, key: &str) -> Option<usize> {
        let (path, id) = match key.rsplit_once('/') {
            Some((path, id)) => (path.split('/').collect(), id),
            None => (Vec::new(), key),
        };
        self.signals
            .iter()
            .position(|signal| signal.id == id && signal.path == path)
    }

    /// The signals of one level, each with its number: those of the
    /// instance at the end of `path`, or of the top for an empty one.
    pub fn level<'a>(&'a self, path: &'a [Id]) -> impl Iterator<Item = (usize, &'a Signal)> {
        let all = self.signals.iter().enumerate();
        all.filter(move |(_, signal)| signal.path == path)
    }

    /// Sets the most memory the history may take; see
    /// [`History::set_cap`].
    pub fn set_history_cap(&mut self, bytes: usize) {
        self.history.set_cap(bytes);
    }

    /// A simulator at time zero with every input at what drives it. A
    /// clock starts low.
    fn start(netlist: &Netlist, power_up: PowerUp, inputs: &[Input]) -> Result<Sim, String> {
        let options = Options {
            engine: Engine::Fast,
            power_up,
            ..Options::default()
        };
        let mut sim = Sim::new(netlist, options).map_err(|error| error.to_string())?;
        for input in inputs {
            let value = match &input.drive {
                Drive::Value(value) => value.clone(),
                Drive::Clock { .. } => Value::zeros(1),
            };
            sim.poke(input.signal, value);
        }
        sim.settle().map_err(|error| error.to_string())?;
        Ok(sim)
    }

    pub fn time(&self) -> u64 {
        self.time
    }

    pub fn power_up(&self) -> PowerUp {
        self.power_up
    }

    pub fn inputs(&self) -> &[Input] {
        &self.inputs
    }

    /// Every port and net at every level: the top module's first, ports
    /// then nets in the order of the drawing, and then those of each
    /// instance of another module, in the order of the instances, each
    /// followed by what is inside it.
    pub fn signals(&self) -> &[Signal] {
        &self.signals
    }

    /// The value now of a signal, by its place in [`Session::signals`].
    pub fn value(&self, number: usize) -> Value {
        self.sim.read(&self.signals[number].parts)
    }

    /// The value now of every signal.
    pub fn values(&self) -> Vec<Value> {
        (0..self.signals.len())
            .map(|number| self.value(number))
            .collect()
    }

    /// The memories of the design, at every level: each by the way to it,
    /// as `cpu.ram.mem`, with its place in the netlist, how many words it
    /// has, how wide each is, and the index of its first word as its
    /// Verilog declares it (`reg [7:0] mem [16:31]`: 16).
    pub fn memories(&self) -> Vec<Memory> {
        let number =
            |params: &std::collections::BTreeMap<String, Param>, key: &str| match params.get(key) {
                Some(Param::Bits(value)) => {
                    let width = value.width().min(64);
                    let raw = value.slice(0, width).to_u64().unwrap_or(0);
                    // Yosys gives OFFSET signed, 32 bits.
                    if width == 32 {
                        i64::from(raw as u32 as i32)
                    } else {
                        raw as i64
                    }
                }
                Some(Param::Str(text)) => text.parse().unwrap_or(0),
                None => 0,
            };
        self.netlist
            .cells
            .iter()
            .enumerate()
            .filter(|(_, cell)| cell.kind == CellKind::MemV2)
            .map(|(at, cell)| {
                // A cell Yosys named for itself: the memory's own name, from
                // MEMID, in its place.
                let name = match (cell.name.rsplit_once('.'), cell.params.get("MEMID")) {
                    (Some((path, last)), Some(Param::Str(id))) if last.starts_with('$') => {
                        format!("{path}.{}", id.trim_start_matches('\\'))
                    }
                    (None, Some(Param::Str(id))) if cell.name.starts_with('$') => {
                        id.trim_start_matches('\\').to_owned()
                    }
                    _ => cell.name.clone(),
                };
                Memory {
                    name,
                    cell: at,
                    size: number(&cell.params, "SIZE").max(0) as u32,
                    width: number(&cell.params, "WIDTH").max(0) as u32,
                    first: number(&cell.params, "OFFSET"),
                }
            })
            .collect()
    }

    /// A word of a memory now: `index` as its Verilog numbers its words.
    pub fn memory_word(&self, memory: &Memory, index: i64) -> Option<Value> {
        let at = usize::try_from(index.checked_sub(memory.first)?).ok()?;
        self.sim.memory(memory.cell)?.get(at).cloned()
    }

    /// Sets a word of a memory, now, as a testbench does by its way into
    /// the design (`dut.ram.mem[3] = 8'h5a`): `index` as the Verilog
    /// numbers the words, the value cut or widened to a word. A word past
    /// the memory's ends is left alone, as Verilog does. Time does not
    /// move, and it is not a step of the run: a bench saved of it does not
    /// have it.
    pub fn set_memory_word(
        &mut self,
        memory: &Memory,
        index: i64,
        value: Value,
    ) -> Result<(), String> {
        let Some(at) = index
            .checked_sub(memory.first)
            .and_then(|at| usize::try_from(at).ok())
        else {
            return Ok(());
        };
        if at >= memory.size as usize {
            return Ok(());
        }
        // Cut, or widened with zeros, to a word.
        let value = Value::from_bits((0..memory.width).map(|bit| {
            if bit < value.width() {
                value.bit(bit)
            } else {
                creda_core::Bit::Zero
            }
        }));
        self.sim.set_memory_word(memory.cell, at, value)?;
        self.settle()?;
        self.note();
        Ok(())
    }

    /// The value now of the port or net with this name: a name of the
    /// top module, or one by the way to it, as `big.calc.sum`.
    pub fn value_of(&self, name: &str) -> Option<Value> {
        match self.signals.iter().position(|signal| signal.name == name) {
            Some(number) => Some(self.value(number)),
            // A wire inside a Verilog block, which is not drawn.
            None => {
                let net = &self.netlist.nets[*self.nets.get(name)?];
                Some(self.sim.read(&net.parts))
            }
        }
    }

    /// Every public net of the design by its name, and its width: the
    /// drawn ones of [`Session::signals`], and the wires inside Verilog
    /// blocks, which a testbench may read by the way to them.
    pub fn nets(&self) -> impl Iterator<Item = (&str, u32)> {
        self.nets
            .iter()
            .map(|(name, &at)| (name.as_str(), self.netlist.nets[at].width))
    }

    fn input(&self, name: &str) -> Result<usize, String> {
        let found = self.inputs.iter().position(|input| input.name == name);
        found.ok_or_else(|| format!("the top module has no input `{name}`"))
    }

    fn settle(&mut self) -> Result<(), String> {
        self.sim.settle().map_err(|error| error.to_string())
    }

    /// Gives an input a value, now. Time does not move. An input that
    /// was a clock stops being one.
    pub fn set(&mut self, name: &str, value: Value) -> Result<(), String> {
        let number = self.input(name)?;
        let input = &mut self.inputs[number];
        if value.width() != input.width {
            return Err(format!(
                "`{name}` is {} bits wide and the value is {}",
                input.width,
                value.width()
            ));
        }
        input.drive = Drive::Value(value.clone());
        self.sim.poke(input.signal, value.clone());
        self.log.push(Step {
            at: self.time,
            input: name.to_owned(),
            what: What::Value(value.clone()),
        });
        // In the history it stops being a clock, if it was one, and has
        // this value from now.
        if let Some(signal) = self.input_of.iter().position(|each| *each == Some(number)) {
            self.history.stop_clock(signal, self.time);
            self.history.record(signal, self.time, &value);
            self.last[signal] = value;
        }
        self.settle()?;
        self.note();
        Ok(())
    }

    /// The same, from text: see [`parse_value`].
    pub fn set_text(&mut self, name: &str, text: &str) -> Result<(), String> {
        let width = self.inputs[self.input(name)?].width;
        self.set(name, parse_value(text, width)?)
    }

    /// Makes a one bit input a clock: low now, rising half a period
    /// from now. The period is a whole, even number of time units.
    pub fn set_clock(&mut self, name: &str, period: u64) -> Result<(), String> {
        let number = self.input(name)?;
        let time = self.time;
        let input = &mut self.inputs[number];
        if input.width != 1 {
            return Err(format!(
                "`{name}` is {} bits wide; a clock is one bit",
                input.width
            ));
        }
        if period < 2 || !period.is_multiple_of(2) {
            return Err(format!(
                "a clock's period is an even number of time units, 2 or more, not {period}"
            ));
        }
        input.drive = Drive::Clock {
            period,
            since: time,
        };
        self.sim.poke(input.signal, Value::zeros(1));
        self.log.push(Step {
            at: time,
            input: name.to_owned(),
            what: What::Clock(period),
        });
        if let Some(signal) = self.input_of.iter().position(|each| *each == Some(number)) {
            self.history.clock(signal, time, period);
            self.last[signal] = Value::zeros(1);
        }
        self.settle()?;
        self.note();
        Ok(())
    }

    /// When the next edge of any clock is, if there is a clock.
    pub fn next_edge(&self) -> Option<u64> {
        let edges = self.inputs.iter().filter_map(|input| match input.drive {
            Drive::Clock { period, since } => Some(clock(period, since, self.time).1),
            Drive::Value(_) => None,
        });
        edges.min()
    }

    /// Moves time on by `units`, through every clock edge on the way.
    /// After each instant at which something changed, `each` is called.
    pub fn wait_with(&mut self, units: u64, each: &mut dyn FnMut(&Session)) -> Result<(), String> {
        let target = self.time + units;
        while let Some(edge) = self.next_edge().filter(|edge| *edge <= target) {
            self.sim.advance(edge).map_err(|error| error.to_string())?;
            self.time = edge;
            for input in &self.inputs {
                if let Drive::Clock { period, since } = input.drive
                    && (edge - since).is_multiple_of(period / 2)
                {
                    let level = clock(period, since, edge).0;
                    self.sim.poke(input.signal, Value::from_u64(1, level));
                }
            }
            self.settle()?;
            self.note();
            each(self);
        }
        self.sim
            .advance(target)
            .map_err(|error| error.to_string())?;
        self.time = target;
        self.history.reach(target);
        Ok(())
    }

    /// Moves time on by `units`, through every clock edge on the way.
    pub fn wait(&mut self, units: u64) -> Result<(), String> {
        self.wait_with(units, &mut |_| {})
    }

    /// Moves time to the next edge of any clock and applies it. Returns
    /// false, and does nothing, if no input is a clock.
    pub fn step_edge(&mut self) -> Result<bool, String> {
        match self.next_edge() {
            Some(edge) => self.wait(edge - self.time).map(|()| true),
            None => Ok(false),
        }
    }

    /// The period of the fastest clock, if there is a clock.
    pub fn cycle(&self) -> Option<u64> {
        let periods = self.inputs.iter().filter_map(|input| match input.drive {
            Drive::Clock { period, .. } => Some(period),
            Drive::Value(_) => None,
        });
        periods.min()
    }

    /// Moves time on by `cycles` periods of the fastest clock. Returns
    /// false, and does nothing, if no input is a clock.
    pub fn run(&mut self, cycles: u64) -> Result<bool, String> {
        match self.cycle() {
            Some(period) => self.wait(period * cycles).map(|()| true),
            None => Ok(false),
        }
    }

    /// Back to time zero, with registers powered up as said. Every
    /// input keeps what drives it, a clock starting again from low. The
    /// log starts again with those.
    pub fn reset(&mut self, power_up: PowerUp) -> Result<(), String> {
        self.log.clear();
        self.unwatch();
        for input in &mut self.inputs {
            let what = match &mut input.drive {
                Drive::Value(value) => What::Value(value.clone()),
                Drive::Clock { period, since } => {
                    *since = 0;
                    What::Clock(*period)
                }
            };
            self.log.push(Step {
                at: 0,
                input: input.name.clone(),
                what,
            });
        }
        self.power_up = power_up;
        self.time = 0;
        self.sim = Session::start(&self.netlist, power_up, &self.inputs)?;
        self.begin_history();
        Ok(())
    }

    /// Back to time zero, the inputs driven as given from the start (a
    /// value, or a clock's period), before anything settles: a register
    /// with an asynchronous reset sees no reset the drives do not give
    /// it. Inputs not given keep what drives them.
    pub fn start_with(
        &mut self,
        values: &[(String, Value)],
        clocks: &[(String, u64)],
    ) -> Result<(), String> {
        for (name, value) in values {
            let number = self.input(name)?;
            if value.width() != self.inputs[number].width {
                return Err(format!(
                    "`{name}` is {} bits wide and the value is {}",
                    self.inputs[number].width,
                    value.width()
                ));
            }
            self.inputs[number].drive = Drive::Value(value.clone());
        }
        for (name, period) in clocks {
            let number = self.input(name)?;
            if self.inputs[number].width != 1 || *period < 2 || !period.is_multiple_of(2) {
                return Err(format!("`{name}` cannot be a clock of period {period}"));
            }
            self.inputs[number].drive = Drive::Clock {
                period: *period,
                since: 0,
            };
        }
        self.reset(self.power_up)
    }

    /// The steps made so far, in the order made.
    pub fn steps(&self) -> &[Step] {
        &self.log
    }

    /// The run played again from time zero to where it is now, with
    /// these steps (in time order) for its inputs in place of its own:
    /// every input zero until a step gives it something.
    pub fn play_steps(&mut self, steps: &[Step]) -> Result<(), String> {
        let until = self.time;
        for input in &mut self.inputs {
            input.drive = Drive::Value(Value::zeros(input.width));
        }
        self.reset(self.power_up)?;
        self.log.clear();
        for step in steps {
            if step.at < self.time {
                return Err(format!(
                    "a step at {} comes after one at {}",
                    step.at, self.time
                ));
            }
            self.wait(step.at - self.time)?;
            match &step.what {
                What::Value(value) => self.set(&step.input, value.clone()),
                What::Clock(period) => self.set_clock(&step.input, *period),
            }
            .map_err(|error| format!("at {}: {error}", step.at))?;
        }
        if until > self.time {
            self.wait(until - self.time)?;
        }
        Ok(())
    }

    /// An input given `what` from time `at` on, as a step there (in place
    /// of one there for it), the steps after it kept; the run played
    /// again to where it was. Refused, nothing changes.
    pub fn set_from(&mut self, at: u64, name: &str, what: What) -> Result<(), String> {
        if at > self.time {
            return Err(format!(
                "{at} is after the run, which has reached {}",
                self.time
            ));
        }
        let width = self.inputs[self.input(name)?].width;
        match &what {
            What::Value(value) if value.width() != width => {
                return Err(format!(
                    "`{name}` is {width} bits wide and the value is {}",
                    value.width()
                ));
            }
            What::Clock(_) if width != 1 => {
                return Err(format!("`{name}` is {width} bits wide; a clock is one bit"));
            }
            What::Clock(period) if *period < 2 || !period.is_multiple_of(2) => {
                return Err(format!(
                    "a clock's period is an even number of time units, 2 or more, not {period}"
                ));
            }
            _ => {}
        }
        let before = self.log.clone();
        let mut steps: Vec<Step> = before
            .iter()
            .filter(|step| !(step.at == at && step.input == name))
            .cloned()
            .collect();
        let place = steps
            .iter()
            .position(|step| step.at > at)
            .unwrap_or(steps.len());
        steps.insert(
            place,
            Step {
                at,
                input: name.to_owned(),
                what,
            },
        );
        if let Err(error) = self.play_steps(&steps) {
            self.play_steps(&before)?;
            return Err(error);
        }
        Ok(())
    }

    /// Everything done so far: played again on the same project, it
    /// gives the same values at every instant.
    pub fn bench(&self) -> Bench {
        Bench {
            power_up: self.power_up,
            until: self.time,
            steps: self.log.clone(),
        }
    }

    /// Plays a bench on a project, from time zero to its end. After
    /// each instant at which something changed, `each` is called.
    pub fn replay(
        project: &Project,
        bench: &Unsized,
        each: &mut dyn FnMut(&Session),
    ) -> Result<Session, String> {
        let mut session = Session::new(project, bench.power_up)?;
        each(&session);
        for (at, input, what) in &bench.steps {
            session.wait_with(at - session.time, each)?;
            match what {
                Ok(text) => session.set_text(input, text),
                Err(period) => session.set_clock(input, *period),
            }
            .map_err(|error| format!("at {at}: {error}"))?;
            each(&session);
        }
        session.wait_with(bench.until - session.time, each)?;
        Ok(session)
    }
}

#[cfg(test)]
mod tests {
    use super::clock;

    #[test]
    fn a_clock_is_low_then_high() {
        // Period 10, made at 3: rises at 8, falls at 13.
        assert_eq!(clock(10, 3, 3), (0, 8));
        assert_eq!(clock(10, 3, 7), (0, 8));
        assert_eq!(clock(10, 3, 8), (1, 13));
        assert_eq!(clock(10, 3, 12), (1, 13));
        assert_eq!(clock(10, 3, 13), (0, 18));
        assert_eq!(clock(2, 0, 5), (1, 6));
    }
}
