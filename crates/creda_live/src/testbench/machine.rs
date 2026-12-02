//! A testbench run: its processes stepped through time on the design's
//! simulation. At each instant every process that can go goes until it
//! waits; what they give the design's inputs is given to it, and it
//! settles; nonblocking assignments land; and any process whose event
//! came, or whose `wait` is now true, goes again, until none can. Then
//! time moves to the next delay's end or clock edge.
//!
//! At a clock's edge the testbench goes first, as Verilog has it: what
//! wakes on the edge reads the design as it was before it (a register's
//! output has not yet taken its new value), and only then does the design
//! take the edge, and after it what the testbench gave its inputs then.

use std::collections::HashMap;
use std::rc::Rc;

use creda_core::Bit;
use creda_core::value::Value;
use creda_verilog::Sources;

use super::eval::{Leaves, case_matches, eval, place};
use super::format::{Arg, format};
use super::program::{DArg, Dump, LVal, Node, Op, Program, VarKind, X};
use super::{Entry, Failure};
use crate::{Memory, Session};
use creda_core::ops as bits;

/// Where an assignment lands: a variable's word, and bits of it.
#[derive(Clone, Debug)]
struct Place {
    slot: usize,
    word: usize,
    low: i64,
    width: u32,
    /// A word of a memory of the design in place of a variable: the
    /// memory, and the word's index as its Verilog numbers them.
    memory: Option<(Memory, i64)>,
}

#[derive(Clone, Debug)]
enum Wait {
    Ready,
    Until(u64),
    /// For an event: what each of its expressions was when it began.
    Event(Vec<Value>),
    Cond,
    Done,
}

struct Frame {
    back: usize,
    outs: Vec<(usize, LVal)>,
}

struct Proc {
    pc: usize,
    entry: usize,
    always: bool,
    wait: Wait,
    frames: Vec<Frame>,
    counters: Vec<u64>,
}

pub struct Machine {
    program: Rc<Program>,
    sources: Sources,
    pub session: Session,
    values: Vec<Vec<Value>>,
    procs: Vec<Proc>,
    time: u64,
    nba: Vec<(Vec<Place>, Value)>,
    timed: Vec<(u64, Vec<Place>, Value)>,
    seed: i32,
    pub entries: Vec<Entry>,
    pub failures: Vec<Failure>,
    pub finished: bool,
    pub dumpfile: Option<String>,
    /// What each `$dumpvars` run named, in order.
    pub dumps: Vec<Dump>,
    /// `$monitor`: what it shows, what its values were (but `$time`'s)
    /// when it last showed them, and where it is.
    monitor: Option<(Vec<DArg>, Option<Vec<Value>>, usize)>,
    strobes: Vec<(Vec<DArg>, usize)>,
    pushed: Vec<Option<Value>>,
    plusargs: Vec<String>,
    /// The process running, for what it says.
    running: usize,
    /// Text written by `$write` not yet ended by a newline.
    pending: String,
    /// How many steps a process may take in one instant.
    most: u64,
    /// At a clock's edge the design has not yet taken: each clock as the
    /// testbench sees it, after the edge.
    clocks_after: Vec<(String, Value)>,
    /// The design's memories, by their names in the session.
    memories: HashMap<String, Memory>,
    /// The testbench's own wires and regs watched, once a `$dumpvars`
    /// names the testbench: each one's place, and its value when last
    /// looked at.
    watching: Option<Vec<(usize, Option<Value>)>>,
}

/// The most of the testbench's own wires and regs a run keeps.
const MOST_WATCHED: usize = 200;

/// How many times the processes may wake each other in one instant.
const DELTAS: usize = 100_000;

/// IEEE 1364's `$random`, as Icarus Verilog has it.
pub fn random(seed: &mut i32) -> i32 {
    fn uniform(seed: &mut i32, start: i32, end: i32) -> f64 {
        let d = 0.000_000_119_209_289_550_781_25;
        if *seed == 0 {
            *seed = 259_341_593;
        }
        let (a, b) = if start >= end {
            (0.0, 2_147_483_647.0)
        } else {
            (f64::from(start), f64::from(end))
        };
        *seed = seed.wrapping_mul(69069).wrapping_add(1);
        let stemp = ((*seed as u32) >> 9) | 0x3f80_0000;
        let mut c = f64::from(f32::from_bits(stemp));
        c += c * d;
        (b - a) * (c - 1.0) + a
    }
    let u = uniform(seed, i32::MIN, i32::MAX);
    let r = (u + 2_147_483_648.0) / 4_294_967_295.0;
    let r = r * 4_294_967_296.0 - 2_147_483_648.0;
    let i = if r >= 0.0 {
        r.trunc()
    } else {
        (r - 1.0).trunc()
    };
    i as i64 as i32
}

impl Machine {
    pub fn new(
        program: Program,
        sources: Sources,
        session: Session,
        plusargs: Vec<String>,
        most: u64,
    ) -> Self {
        let values = program
            .vars
            .iter()
            .map(|var| {
                let start = match var.kind {
                    VarKind::Event => Value::zeros(var.width),
                    // `integer` and the like start at X too, as Icarus has them.
                    _ => Value::filled(var.width, Bit::X),
                };
                vec![start; var.words()]
            })
            .collect();
        let procs = program
            .processes
            .iter()
            .map(|process| Proc {
                pc: process.entry,
                entry: process.entry,
                always: process.always,
                wait: Wait::Ready,
                frames: Vec::new(),
                counters: vec![0; program.counters],
            })
            .collect();
        let inputs = program.inputs.len();
        let memories = session
            .memories()
            .into_iter()
            .map(|memory| (memory.name.clone(), memory))
            .collect();
        Machine {
            program: Rc::new(program),
            sources,
            session,
            values,
            procs,
            time: 0,
            nba: Vec::new(),
            timed: Vec::new(),
            seed: 0,
            entries: Vec::new(),
            failures: Vec::new(),
            finished: false,
            dumpfile: None,
            dumps: Vec::new(),
            monitor: None,
            strobes: Vec::new(),
            pushed: vec![None; inputs],
            clocks_after: Vec::new(),
            plusargs,
            running: 0,
            pending: String::new(),
            most,
            memories,
            watching: None,
        }
    }

    fn line(&self, pc: usize) -> usize {
        let span = self.program.spans.get(pc).copied().unwrap_or_default();
        self.sources.line_column(span).0
    }

    fn fail(&mut self, pc: usize, message: String) {
        let line = self.line(pc);
        self.failures.push(Failure {
            time: self.time,
            line,
            message,
        });
    }

    /// Runs to `$finish`, to when nothing more can happen, or to `limit`.
    pub fn run(&mut self, limit: u64) -> Result<(), String> {
        let program = self.program.clone();
        // Variables given values where they are declared, and the clocks.
        for (slot, var) in program.vars.iter().enumerate() {
            if let Some(init) = &var.init {
                let value = eval(init, var.width.max(init.width), init.signed, self)?;
                self.values[slot][0] = bits::resize(&value, var.width, init.signed);
            }
        }
        // The design starts with what the testbench starts with.
        let mut starts = Vec::new();
        for (at, (port, width, node)) in program.inputs.iter().enumerate() {
            if program.clocks.iter().any(|(clock, _)| clock == port) {
                continue;
            }
            let value = match node {
                Some(node) => {
                    let value = eval(node, node.width.max(*width), node.signed, self)?;
                    bits::resize(&value, *width, node.signed)
                }
                None => Value::filled(*width, Bit::Z),
            };
            self.pushed[at] = Some(value.clone());
            starts.push((port.clone(), value));
        }
        let clocks: Vec<(String, u64)> = program
            .clocks
            .iter()
            .map(|(port, half)| (port.clone(), half * 2))
            .collect();
        self.session.start_with(&starts, &clocks)?;
        loop {
            self.instant()?;
            if self.finished {
                break;
            }
            // When next: a delay's end, a nonblocking assignment's time,
            // or a clock's edge if anything waits on the design.
            let mut next: Option<u64> = None;
            let mut sooner = |time: u64| next = Some(next.map_or(time, |now: u64| now.min(time)));
            let mut waiting = self.monitor.is_some();
            for proc in &self.procs {
                match proc.wait {
                    Wait::Until(time) => sooner(time),
                    Wait::Event(_) | Wait::Cond => waiting = true,
                    _ => {}
                }
            }
            for (time, _, _) in &self.timed {
                sooner(*time);
            }
            if waiting && let Some(edge) = self.session.next_edge() {
                sooner(edge);
            }
            // With nothing left to wake but a clock still going, the run
            // goes on, as Icarus's would, to the limit.
            let next = match next {
                Some(next) => next,
                None if !self.program.clocks.is_empty() => limit + 1,
                None => break,
            };
            if next > limit {
                if self.time < limit {
                    self.session.wait(limit - self.time)?;
                    self.time = limit;
                }
                self.failures.push(Failure {
                    time: limit,
                    line: 0,
                    message: format!("stopped at time {limit}, the limit, before `$finish`"),
                });
                break;
            }
            // A clock's edge: the design brought to just before it, the
            // testbench to see the clocks after it.
            let edges: Vec<(String, Value)> = self
                .program
                .clocks
                .iter()
                .filter(|(_, half)| *half > 0 && next.is_multiple_of(*half))
                .map(|(port, half)| (port.clone(), Value::from_u64(1, (next / half) % 2)))
                .collect();
            if !edges.is_empty() && self.session.next_edge() == Some(next) {
                if next - self.time > 1 {
                    self.session.wait(next - self.time - 1)?;
                }
                self.clocks_after = edges;
            } else {
                self.session.wait(next - self.time)?;
            }
            self.time = next;
            for proc in &mut self.procs {
                if matches!(proc.wait, Wait::Until(time) if time <= next) {
                    proc.wait = Wait::Ready;
                    proc.pc += 1;
                }
            }
            let due: Vec<(u64, Vec<Place>, Value)> = self
                .timed
                .iter()
                .filter(|(time, _, _)| *time <= next)
                .cloned()
                .collect();
            self.timed.retain(|(time, _, _)| *time > next);
            for (_, places, value) in due {
                self.nba.push((places, value));
            }
        }
        if !self.pending.is_empty() {
            let text = std::mem::take(&mut self.pending);
            self.entries.push(Entry {
                time: self.time,
                line: 0,
                text,
                failed: false,
            });
        }
        Ok(())
    }

    /// Everything that happens at this instant.
    fn instant(&mut self) -> Result<(), String> {
        for _ in 0..DELTAS {
            let mut ran = false;
            for at in 0..self.procs.len() {
                if matches!(self.procs[at].wait, Wait::Ready) {
                    ran = true;
                    self.step(at)?;
                    if self.finished {
                        // What was given in the instant `$finish` came
                        // in is given to the design, as Icarus has it.
                        self.take_edge()?;
                        self.push_inputs()?;
                        return Ok(());
                    }
                }
            }
            // Verilog's order in an instant: what is active goes until it
            // waits, the design settling and events waking as it does;
            // then what waited `#0`; then nonblocking assignments land.
            // Before a clock's edge is taken, what is given to the design
            // waits for it.
            if self.clocks_after.is_empty() {
                self.push_inputs()?;
            }
            let woke = self.wake()?;
            if ran || woke {
                continue;
            }
            let mut resumed = false;
            for proc in &mut self.procs {
                if matches!(proc.wait, Wait::Until(time) if time <= self.time) {
                    proc.wait = Wait::Ready;
                    proc.pc += 1;
                    resumed = true;
                }
            }
            if resumed {
                continue;
            }
            // What woke on the edge has gone as far as it goes: the
            // design takes the edge, and what it gives wakes what waits.
            if !self.clocks_after.is_empty() {
                self.take_edge()?;
                continue;
            }
            if !self.nba.is_empty() {
                for (places, value) in std::mem::take(&mut self.nba) {
                    self.write_places(&places, &value)?;
                }
                continue;
            }
            self.end_of_instant()?;
            return Ok(());
        }
        Err(format!(
            "at time {}, the processes go on waking each other without end",
            self.time
        ))
    }

    /// The clock's edge the testbench has seen, taken by the design; then
    /// what the testbench gave its inputs meanwhile.
    fn take_edge(&mut self) -> Result<(), String> {
        if self.clocks_after.is_empty() {
            return Ok(());
        }
        self.clocks_after.clear();
        self.session.wait(1)?;
        self.push_inputs()
    }

    /// Starts keeping the testbench's own wires and regs: not arrays,
    /// events or what the design's outputs drive (those are the design's
    /// own to probe), nor what the compiler made for itself.
    fn start_watching(&mut self) -> Result<(), String> {
        let program = self.program.clone();
        // A reg that is an input of the design, as given it: the design's.
        let inputs: Vec<usize> = program
            .inputs
            .iter()
            .filter_map(|(_, _, given)| match given.as_ref().map(|node| &node.x) {
                Some(X::Var(slot)) => Some(*slot),
                _ => None,
            })
            .collect();
        let slots: Vec<usize> = program
            .own
            .iter()
            .copied()
            .filter(|&slot| {
                let var = &program.vars[slot];
                var.array.is_none()
                    && !inputs.contains(&slot)
                    && matches!(var.kind, VarKind::Store | VarKind::Wire(_))
                    && !var.name.starts_with('(')
            })
            .take(MOST_WATCHED)
            .collect();
        self.session.watch(
            slots
                .iter()
                .map(|&slot| (program.vars[slot].name.clone(), program.vars[slot].width))
                .collect(),
        );
        self.watching = Some(slots.into_iter().map(|slot| (slot, None)).collect());
        self.look_at_watched()
    }

    /// Each watched wire or reg that changed, kept with the time.
    fn look_at_watched(&mut self) -> Result<(), String> {
        let Some(mut watching) = self.watching.take() else {
            return Ok(());
        };
        let program = self.program.clone();
        let time = self.session.time();
        for (number, (slot, last)) in watching.iter_mut().enumerate() {
            let var = &program.vars[*slot];
            let node = Node {
                x: X::Var(*slot),
                width: var.width,
                signed: var.signed,
            };
            let value = eval(&node, var.width, var.signed, self)?;
            if last.as_ref() != Some(&value) {
                self.session.record_watched(number, time, &value);
                *last = Some(value);
            }
        }
        self.watching = Some(watching);
        Ok(())
    }

    fn end_of_instant(&mut self) -> Result<(), String> {
        self.look_at_watched()?;
        for (args, pc) in std::mem::take(&mut self.strobes) {
            let text = self.show(&args, 'd')?;
            self.say(pc, format!("{text}\n"), false);
        }
        if let Some((args, last, pc)) = self.monitor.take() {
            // Shown again when a value it shows changes; the time
            // passing is not a change.
            let mut values = Vec::new();
            for arg in &args {
                if let DArg::Value(node) = arg
                    && !matches!(node.x, X::Time)
                {
                    values.push(eval(node, node.width, node.signed, self)?);
                }
            }
            if last.as_ref() != Some(&values) {
                let text = self.show(&args, 'd')?;
                self.say(pc, format!("{text}\n"), false);
            }
            self.monitor = Some((args, Some(values), pc));
        }
        Ok(())
    }

    /// Waiting processes whose event came or whose condition holds.
    fn wake(&mut self) -> Result<bool, String> {
        let program = self.program.clone();
        let mut woke = false;
        for at in 0..self.procs.len() {
            let pc = self.procs[at].pc;
            match self.procs[at].wait.clone() {
                Wait::Event(before) => {
                    let Op::Event(items) = &program.code[pc] else {
                        continue;
                    };
                    let mut fired = false;
                    let mut now = Vec::new();
                    for ((edge, node), old) in items.iter().zip(&before) {
                        let value = eval(node, node.width, node.signed, self)?;
                        let happened = match edge.as_deref() {
                            None => !bits::same(old, &value),
                            Some(kind) => {
                                let (from, to) = (low_bit(old), low_bit(&value));
                                let rose = matches!(
                                    (from, to),
                                    (Bit::Zero, Bit::One | Bit::X | Bit::Z)
                                        | (Bit::X | Bit::Z, Bit::One)
                                );
                                let fell = matches!(
                                    (from, to),
                                    (Bit::One, Bit::Zero | Bit::X | Bit::Z)
                                        | (Bit::X | Bit::Z, Bit::Zero)
                                );
                                match kind {
                                    "posedge" => rose,
                                    "negedge" => fell,
                                    _ => rose || fell,
                                }
                            }
                        };
                        fired |= happened;
                        now.push(value);
                    }
                    if fired {
                        self.procs[at].wait = Wait::Ready;
                        self.procs[at].pc += 1;
                        woke = true;
                    } else {
                        self.procs[at].wait = Wait::Event(now);
                    }
                }
                Wait::Cond => {
                    let Op::Wait(cond) = &program.code[pc] else {
                        continue;
                    };
                    let value = eval(cond, cond.width, cond.signed, self)?;
                    if bits::truth(&value) == Some(true) {
                        self.procs[at].wait = Wait::Ready;
                        self.procs[at].pc += 1;
                        woke = true;
                    }
                }
                _ => {}
            }
        }
        Ok(woke)
    }

    /// What the testbench gives the design's inputs, given to it where
    /// it changed (all of it at the start).
    fn push_inputs(&mut self) -> Result<(), String> {
        let program = self.program.clone();
        for (at, (port, width, node)) in program.inputs.iter().enumerate() {
            let clocked = program.clocks.iter().any(|(clock, _)| clock == port);
            if clocked {
                continue;
            }
            let value = match node {
                Some(node) => {
                    let value = eval(node, node.width.max(*width), node.signed, self)?;
                    bits::resize(&value, *width, node.signed)
                }
                None => Value::filled(*width, Bit::Z),
            };
            if self.pushed[at].as_ref() != Some(&value) {
                self.session.set(port, value.clone())?;
                self.pushed[at] = Some(value);
            }
        }
        Ok(())
    }

    fn say(&mut self, pc: usize, text: String, failed: bool) {
        let line = self.line(pc);
        let mut text = std::mem::take(&mut self.pending) + &text;
        if !text.ends_with('\n') {
            self.pending = text;
            return;
        }
        text.pop();
        self.entries.push(Entry {
            time: self.time,
            line,
            text,
            failed,
        });
    }

    fn show(&mut self, args: &[DArg], default: char) -> Result<String, String> {
        let mut given = Vec::new();
        for arg in args {
            given.push(match arg {
                DArg::Format(text) => Arg::Format(text.clone()),
                DArg::Empty => Arg::Empty,
                DArg::Value(node) => {
                    Arg::Value(eval(node, node.width, node.signed, self)?, node.signed)
                }
            });
        }
        let module = self.program.module.clone();
        Ok(format(&given, &module, self.program.scale, default))
    }

    /// One process, until it waits or ends.
    fn step(&mut self, at: usize) -> Result<(), String> {
        let program = self.program.clone();
        self.running = at;
        let mut steps = 0u64;
        loop {
            steps += 1;
            if steps > self.most {
                let pc = self.procs[at].pc;
                self.fail(pc, "a loop that never waits: the run stopped here".into());
                self.finished = true;
                return Ok(());
            }
            let pc = self.procs[at].pc;
            match &program.code[pc] {
                Op::Assign {
                    lhs,
                    rhs,
                    nonblocking,
                    delay,
                } => {
                    let places = self.places(lhs)?;
                    let width: u32 = places.iter().map(|place| place.width).sum();
                    let value = eval(rhs, rhs.width.max(width), rhs.signed, self)?;
                    let value = bits::resize(&value, width, rhs.signed);
                    match (nonblocking, delay) {
                        (false, _) => self.write_places(&places, &value)?,
                        (true, None) => self.nba.push((places, value)),
                        (true, Some(delay)) => {
                            let by = self.amount(delay)?;
                            self.timed.push((self.time + by, places, value));
                        }
                    }
                    self.procs[at].pc += 1;
                }
                Op::Delay(delay) => {
                    let by = self.amount(delay)?;
                    self.procs[at].wait = Wait::Until(self.time + by);
                    return Ok(());
                }
                Op::Event(items) => {
                    let mut now = Vec::new();
                    for (_, node) in items {
                        now.push(eval(node, node.width, node.signed, self)?);
                    }
                    self.procs[at].wait = Wait::Event(now);
                    return Ok(());
                }
                Op::Wait(cond) => {
                    let value = eval(cond, cond.width, cond.signed, self)?;
                    if bits::truth(&value) == Some(true) {
                        self.procs[at].pc += 1;
                    } else {
                        self.procs[at].wait = Wait::Cond;
                        return Ok(());
                    }
                }
                Op::Jump(to) => self.procs[at].pc = *to,
                Op::JumpIfNot(cond, to) => {
                    let value = eval(cond, cond.width, cond.signed, self)?;
                    self.procs[at].pc = if bits::truth(&value) == Some(true) {
                        pc + 1
                    } else {
                        *to
                    };
                }
                Op::Case {
                    kind,
                    subject,
                    arms,
                    default,
                } => {
                    let wide = arms
                        .iter()
                        .flat_map(|(values, _)| values.iter().map(|value| value.width))
                        .fold(subject.width, u32::max);
                    let signed = subject.signed
                        && arms
                            .iter()
                            .all(|(values, _)| values.iter().all(|value| value.signed));
                    let subject = eval(subject, wide, signed, self)?;
                    let mut target = *default;
                    'arms: for (values, start) in arms {
                        for value in values {
                            let item = eval(value, wide, signed, self)?;
                            if case_matches(kind, &subject, &item) {
                                target = *start;
                                break 'arms;
                            }
                        }
                    }
                    self.procs[at].pc = target;
                }
                Op::CountFrom(counter, count) => {
                    let value = eval(count, count.width, count.signed, self)?;
                    self.procs[at].counters[*counter] =
                        bits::to_i64(&value, count.signed).unwrap_or(0).max(0) as u64;
                    self.procs[at].pc += 1;
                }
                Op::CountDown(counter, exit) => {
                    let left = &mut self.procs[at].counters[*counter];
                    if *left == 0 {
                        self.procs[at].pc = *exit;
                    } else {
                        *left -= 1;
                        self.procs[at].pc += 1;
                    }
                }
                Op::Call(index, args) => {
                    let sub = program.subs[*index].clone();
                    let mut outs = Vec::new();
                    for ((_, slot), (value, back)) in sub.ports.iter().zip(args) {
                        if let Some(value) = value {
                            let var = &program.vars[*slot];
                            let given =
                                eval(value, value.width.max(var.width), value.signed, self)?;
                            self.values[*slot][0] = bits::resize(&given, var.width, value.signed);
                        }
                        if let Some(back) = back {
                            outs.push((*slot, back.clone()));
                        }
                    }
                    self.procs[at].frames.push(Frame { back: pc + 1, outs });
                    self.procs[at].pc = sub.entry;
                }
                Op::Return => {
                    let Some(frame) = self.procs[at].frames.pop() else {
                        self.procs[at].wait = Wait::Done;
                        return Ok(());
                    };
                    for (slot, back) in frame.outs {
                        let value = self.values[slot][0].clone();
                        let places = self.places(&back)?;
                        self.write_places(&places, &value)?;
                    }
                    self.procs[at].pc = frame.back;
                }
                Op::Show(kind, args) => {
                    let default = match kind.chars().last() {
                        Some('b') if kind.ends_with("yb") || kind.ends_with("eb") => 'b',
                        Some('h') if kind.ends_with("yh") || kind.ends_with("eh") => 'h',
                        Some('o') if kind.ends_with("yo") || kind.ends_with("eo") => 'o',
                        _ => 'd',
                    };
                    let text = self.show(args, default)?;
                    match kind.as_str() {
                        "$strobe" => self.strobes.push((args.clone(), pc)),
                        "$write" | "$writeb" | "$writeh" | "$writeo" => self.say(pc, text, false),
                        "$error" | "$fatal" => {
                            let said = if text.is_empty() {
                                kind[1..].to_owned()
                            } else {
                                text.clone()
                            };
                            self.fail(pc, said.clone());
                            self.say(pc, format!("{}: {said}\n", kind[1..].to_uppercase()), true);
                        }
                        "$warning" | "$info" => {
                            self.say(pc, format!("{}: {text}\n", kind[1..].to_uppercase()), false)
                        }
                        _ => {
                            let failed = text.starts_with("FAIL") || text.starts_with("ERROR");
                            if failed {
                                self.fail(pc, text.clone());
                            }
                            self.say(pc, format!("{text}\n"), failed);
                        }
                    }
                    self.procs[at].pc += 1;
                }
                Op::Monitor(args) => {
                    self.monitor = Some((args.clone(), None, pc));
                    self.procs[at].pc += 1;
                }
                Op::Finish => {
                    self.finished = true;
                    self.procs[at].pc += 1;
                    return Ok(());
                }
                Op::Trigger(slot) => {
                    let count = bits::add(&self.values[*slot][0], &Value::from_u64(64, 1));
                    self.values[*slot][0] = count;
                    self.procs[at].pc += 1;
                }
                Op::DumpVars(dumps) => {
                    self.dumps.extend(dumps.iter().cloned());
                    // The testbench named: its own wires and regs kept.
                    if dumps.iter().any(|dump| dump.from.is_none()) && self.watching.is_none() {
                        self.start_watching()?;
                    }
                    self.procs[at].pc += 1;
                }
                Op::DumpFile(name) => {
                    let name = match name {
                        DArg::Value(node) => {
                            let value = eval(node, node.width, node.signed, self)?;
                            format(
                                &[Arg::Format("%0s".into()), Arg::Value(value, false)],
                                "",
                                1,
                                'd',
                            )
                        }
                        DArg::Format(text) => text.clone(),
                        DArg::Empty => "dump.vcd".into(),
                    };
                    self.dumpfile = Some(name);
                    self.procs[at].pc += 1;
                }
                Op::Nothing => self.procs[at].pc += 1,
                Op::End => {
                    let proc = &mut self.procs[at];
                    if proc.always {
                        proc.pc = proc.entry;
                    } else {
                        proc.wait = Wait::Done;
                        return Ok(());
                    }
                }
            }
        }
    }

    fn amount(&mut self, delay: &Node) -> Result<u64, String> {
        let value = eval(delay, delay.width, delay.signed, self)?;
        Ok(bits::to_i64(&value, delay.signed).unwrap_or(0).max(0) as u64)
    }

    // ---- assignment ----

    fn index_of(&mut self, node: &Node) -> Result<Option<i64>, String> {
        let value = eval(node, node.width, node.signed, self)?;
        Ok(bits::index(&value, node.signed))
    }

    /// Where an assignment lands, its indices worked out now.
    fn places(&mut self, lval: &LVal) -> Result<Vec<Place>, String> {
        let program = self.program.clone();
        let whole = |slot: usize, word: usize| Place {
            slot,
            word,
            low: 0,
            width: program.vars[slot].width,
            memory: None,
        };
        Ok(match lval {
            LVal::Var(slot) => vec![whole(*slot, 0)],
            LVal::Bit(slot, index) => {
                let var = &program.vars[*slot];
                let low = self
                    .index_of(index)?
                    .map_or(-1_000_000, |at| place(at, var.msb, var.lsb));
                vec![Place {
                    slot: *slot,
                    word: 0,
                    low,
                    width: 1,
                    memory: None,
                }]
            }
            LVal::Part(slot, op, first, second) => {
                vec![self.part_place(*slot, 0, op, first, second)?]
            }
            LVal::ElemPart(slot, select) => {
                let (index, op, first, second) = select.as_ref();
                let at = self.index_of(index)?;
                let word = at
                    .and_then(|at| program.vars[*slot].word(at))
                    .unwrap_or(usize::MAX);
                vec![self.part_place(*slot, word, op, first, second)?]
            }
            LVal::Elem(slot, index) => {
                let at = self.index_of(index)?;
                match at.and_then(|at| program.vars[*slot].word(at)) {
                    Some(word) => vec![whole(*slot, word)],
                    None => vec![Place {
                        slot: *slot,
                        word: usize::MAX,
                        low: 0,
                        width: program.vars[*slot].width,
                        memory: None,
                    }],
                }
            }
            LVal::ElemBit(slot, index, bit) => {
                let var = &program.vars[*slot];
                let at = self.index_of(index)?;
                let word = at.and_then(|at| var.word(at)).unwrap_or(usize::MAX);
                let low = self
                    .index_of(bit)?
                    .map_or(-1_000_000, |at| place(at, var.msb, var.lsb));
                vec![Place {
                    slot: *slot,
                    word,
                    low,
                    width: 1,
                    memory: None,
                }]
            }
            LVal::DutWord(path, index) => {
                let memory = self.memory(path)?;
                let width = memory.width;
                // An unknown index writes nowhere, as Verilog has it.
                let at = self.index_of(index)?.unwrap_or(i64::MIN);
                vec![Place {
                    slot: usize::MAX,
                    word: usize::MAX,
                    low: 0,
                    width,
                    memory: Some((memory, at)),
                }]
            }
            LVal::Concat(parts) => {
                let mut all = Vec::new();
                for part in parts {
                    all.extend(self.places(part)?);
                }
                all
            }
        })
    }

    /// Where bits `first` to `second` of a variable's `word` are, as
    /// `op` (`:`, `+:` or `-:`) gives them; nowhere if they are unknown.
    fn part_place(
        &mut self,
        slot: usize,
        word: usize,
        op: &str,
        first: &Node,
        second: &Node,
    ) -> Result<Place, String> {
        let (msb, lsb) = (self.program.vars[slot].msb, self.program.vars[slot].lsb);
        let a = self.index_of(first)?;
        let b = self.index_of(second)?;
        let (Some(a), Some(b)) = (a, b) else {
            return Ok(Place {
                slot,
                word,
                low: -1_000_000,
                width: 1,
                memory: None,
            });
        };
        let (top, bottom) = match op {
            ":" => (a, b),
            "+:" => {
                if msb >= lsb {
                    (a + b - 1, a)
                } else {
                    (a, a + b - 1)
                }
            }
            _ => {
                if msb >= lsb {
                    (a, a - b + 1)
                } else {
                    (a - b + 1, a)
                }
            }
        };
        let (high, low) = (place(top, msb, lsb), place(bottom, msb, lsb));
        Ok(Place {
            slot,
            word,
            low: high.min(low),
            width: (high - low).unsigned_abs() as u32 + 1,
            memory: None,
        })
    }

    /// A value written: the first place takes its top bits.
    /// A memory of the design, by its name in the session.
    fn memory(&self, path: &str) -> Result<Memory, String> {
        self.memories
            .get(path)
            .cloned()
            .ok_or_else(|| format!("the design has no memory `{path}`"))
    }

    fn write_places(&mut self, places: &[Place], value: &Value) -> Result<(), String> {
        // Cut or widened to what is written to, as an assignment does.
        let total: u32 = places.iter().map(|place| place.width).sum();
        let value = &bits::resize(value, total, false);
        let mut high = value.width() as i64;
        for place in places {
            let low_bit = high - i64::from(place.width);
            let part = bits::bits_from(value, low_bit, place.width);
            high = low_bit;
            if let Some((memory, at)) = &place.memory {
                if *at != i64::MIN {
                    self.session.set_memory_word(memory, *at, part)?;
                }
                continue;
            }
            let Some(words) = self.values.get_mut(place.slot) else {
                continue;
            };
            let Some(target) = words.get_mut(place.word) else {
                continue;
            };
            if place.low == 0 && place.width == target.width() {
                *target = part;
                continue;
            }
            for offset in 0..place.width {
                let at = place.low + i64::from(offset);
                if at >= 0 && at < i64::from(target.width()) {
                    target.set_bit(at as u32, part.bit(offset));
                }
            }
        }
        Ok(())
    }

    // ---- functions ----

    fn call_function(&mut self, index: usize, args: &[Node]) -> Result<Value, String> {
        let program = self.program.clone();
        let sub = &program.subs[index];
        let mut given = Vec::new();
        for ((_, slot), arg) in sub.ports.iter().zip(args) {
            let var = &program.vars[*slot];
            let value = eval(arg, arg.width.max(var.width), arg.signed, self)?;
            given.push((*slot, bits::resize(&value, var.width, arg.signed)));
        }
        for (slot, value) in given {
            self.values[slot][0] = value;
        }
        // Run its steps in a process of its own, which may not wait.
        let saved = self.running;
        self.procs.push(Proc {
            pc: sub.entry,
            entry: sub.entry,
            always: false,
            wait: Wait::Ready,
            frames: Vec::new(),
            counters: vec![0; program.counters],
        });
        let at = self.procs.len() - 1;
        let result = self.step(at);
        let proc = self.procs.pop().unwrap();
        self.running = saved;
        result?;
        if !matches!(proc.wait, Wait::Done) {
            return Err(format!(
                "the function `{}` waits, and a function may not",
                sub.name
            ));
        }
        let slot = sub.result.unwrap();
        Ok(self.values[slot][0].clone())
    }
}

fn low_bit(value: &Value) -> Bit {
    if value.width() == 0 {
        Bit::X
    } else {
        value.bit(0)
    }
}

impl Leaves for Machine {
    fn leaf(&mut self, node: &Node) -> Result<Value, String> {
        let program = self.program.clone();
        Ok(match &node.x {
            X::Var(slot) => {
                let var = &program.vars[*slot];
                match &var.kind {
                    VarKind::Store | VarKind::Event => self.values[*slot][0].clone(),
                    VarKind::Wire(Some(drive)) => {
                        let value = eval(drive, drive.width.max(var.width), drive.signed, self)?;
                        bits::resize(&value, var.width, drive.signed)
                    }
                    VarKind::Wire(None) => Value::filled(var.width, Bit::Z),
                    VarKind::Clock(port)
                        if let Some((_, level)) =
                            self.clocks_after.iter().find(|(each, _)| each == port) =>
                    {
                        bits::resize(level, var.width, false)
                    }
                    VarKind::Output(port) | VarKind::Clock(port) => {
                        let value = self
                            .session
                            .value_of(port)
                            .ok_or_else(|| format!("the design has no `{port}`"))?;
                        bits::resize(&value, var.width, false)
                    }
                }
            }
            X::Elem(slot, index) => {
                let var = &program.vars[*slot];
                let at = self.index_of(index)?;
                match at.and_then(|at| var.word(at)) {
                    Some(word) => self.values[*slot][word].clone(),
                    None => bits::all_x(var.width),
                }
            }
            X::Dut(path) => self
                .session
                .value_of(path)
                .ok_or_else(|| format!("the design has no `{path}`"))?,
            X::DutWord(path, index) => {
                let memory = self.memory(path)?;
                let word = match self.index_of(index)? {
                    Some(at) => self.session.memory_word(&memory, at),
                    None => None,
                };
                word.unwrap_or_else(|| bits::all_x(memory.width))
            }
            X::Time => Value::from_u64(node.width, self.time),
            X::Random(seed) | X::Urandom(seed) => {
                let number = match seed {
                    Some(place) => {
                        let places = self.places(place)?;
                        let current = self.values[places[0].slot]
                            [places[0].word.min(self.values[places[0].slot].len() - 1)]
                        .clone();
                        let mut seed = bits::to_i64(&bits::resize(&current, 32, true), true)
                            .unwrap_or(0) as i32;
                        let number = random(&mut seed);
                        self.write_places(&places, &bits::from_i64(32, i64::from(seed)))?;
                        number
                    }
                    None => {
                        let mut seed = self.seed;
                        let number = random(&mut seed);
                        self.seed = seed;
                        number
                    }
                };
                bits::from_i64(32, i64::from(number))
            }
            X::Call(index, args) => self.call_function(*index, args)?,
            X::Plusargs(pattern, place) => {
                let prefix = pattern.split('%').next().unwrap_or("").to_owned();
                let found = self
                    .plusargs
                    .iter()
                    .find(|arg| arg.trim_start_matches('+').starts_with(&prefix))
                    .cloned();
                match (found, place) {
                    (None, _) => Value::zeros(32),
                    (Some(_), None) => Value::from_u64(32, 1),
                    (Some(arg), Some(place)) => {
                        let text = arg.trim_start_matches('+')[prefix.len()..].to_owned();
                        let kind = pattern
                            .split('%')
                            .nth(1)
                            .and_then(|rest| rest.chars().next())
                            .unwrap_or('s');
                        let value = match kind {
                            'd' => text
                                .parse::<i64>()
                                .map(|number| bits::from_i64(64, number))
                                .unwrap_or_else(|_| bits::all_x(64)),
                            'h' | 'x' => u64::from_str_radix(&text, 16)
                                .map(|number| Value::from_u64(64, number))
                                .unwrap_or_else(|_| bits::all_x(64)),
                            'b' => u64::from_str_radix(&text, 2)
                                .map(|number| Value::from_u64(64, number))
                                .unwrap_or_else(|_| bits::all_x(64)),
                            _ => bits::from_string(text.as_bytes()),
                        };
                        let places = self.places(place)?;
                        let width: u32 = places.iter().map(|place| place.width).sum();
                        self.write_places(&places, &bits::resize(&value, width, false))?;
                        Value::from_u64(32, 1)
                    }
                }
            }
            _ => return Err("not a value to read".into()),
        })
    }
}
