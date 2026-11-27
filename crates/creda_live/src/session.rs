//! The session: a project's top module in the simulator, with what
//! drives each input and the log of what was done.

use creda_core::elab::elaborate;
use creda_core::ir::Dir;
use creda_core::netlist::{Netlist, Part, SignalId};
use creda_core::value::Value;
use creda_schem::model::Id;
use creda_schem::{Project, lower};
use creda_sim::{Engine, Options, PowerUp, Sim};

use crate::bench::{Bench, Step, Unsized, What, parse_value};
use crate::history::History;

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

/// A port or net of the top module, and where the simulator has it.
#[derive(Clone, Debug)]
pub struct Signal {
    /// Its ID in the drawing.
    pub id: Id,
    pub name: String,
    pub width: u32,
    parts: Vec<Part>,
}

pub struct Session {
    netlist: Netlist,
    sim: Sim,
    power_up: PowerUp,
    time: u64,
    inputs: Vec<Input>,
    signals: Vec<Signal>,
    /// For each signal, which input it is, if it is one.
    input_of: Vec<Option<usize>>,
    log: Vec<Step>,
    history: History,
    /// The values last recorded, of the signals that are not looked at
    /// quickly.
    last: Vec<Value>,
    /// For each signal that is the whole of one signal of the simulator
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

        // Every port and net of the drawing is a signal of the same name.
        let ports = top.ports.iter().map(|port| (&port.id, &port.name));
        let nets = top.nets.iter().map(|net| (&net.id, &net.name));
        let mut signals = Vec::new();
        for (id, name) in ports.chain(nets) {
            let net = netlist
                .nets
                .iter()
                .find(|net| net.public && net.name == *name)
                .ok_or_else(|| format!("`{name}` is drawn but is not in the circuit"))?;
            signals.push(Signal {
                id: id.clone(),
                name: name.clone(),
                width: net.width,
                parts: net.parts.clone(),
            });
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
        let input_of = signals
            .iter()
            .map(|signal| inputs.iter().position(|input| input.id == signal.id))
            .collect();
        let quick = signals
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
        let mut session = Session {
            netlist,
            sim,
            power_up,
            time: 0,
            inputs,
            signals,
            input_of,
            log: Vec::new(),
            history: History::new([]),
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
        self.history = History::new(self.signals.iter().map(|signal| signal.width));
        self.history.set_cap(cap);
        self.last = self.values();
        self.seen = (0..self.signals.len())
            .map(|number| self.planes(number).unwrap_or_default())
            .collect();
        for (number, value) in self.last.iter().enumerate() {
            match self.input_of[number].map(|input| &self.inputs[input].drive) {
                Some(Drive::Clock { period, .. }) => self.history.clock(number, 0, *period),
                _ => self.history.record(number, 0, value),
            }
        }
    }

    /// The two planes now of a signal that can be looked at quickly.
    fn planes(&self, number: usize) -> Option<(u64, u64)> {
        Some(self.sim.peek_word(self.quick[number]?))
    }

    /// Records what has changed since it was last asked. A clock is not
    /// recorded: its period gives every edge.
    fn note(&mut self) {
        for number in 0..self.signals.len() {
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
            let value = self.sim.read(&self.signals[number].parts);
            if value != self.last[number] {
                self.history.record(number, self.time, &value);
                self.last[number] = value;
            }
        }
    }

    /// What every signal was at every time of the run so far.
    pub fn history(&self) -> &History {
        &self.history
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

    /// Every port and net of the top module, ports first, in the order
    /// of the drawing.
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

    /// The value now of the port or net with this name.
    pub fn value_of(&self, name: &str) -> Option<Value> {
        let number = self.signals.iter().position(|signal| signal.name == name)?;
        Some(self.value(number))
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
