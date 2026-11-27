//! Random netlists, simulated by every engine and by Icarus Verilog.
//!
//! A netlist is built from random cells of every supported type, wired to
//! random bits of earlier signals, with some flops fed back from later
//! ones. Random stimulus is applied, and after every step every cell
//! output must be the same wherever it is computed.
//!
//! **Loose** netlists take clocks and resets from anywhere, and change any
//! inputs together. Only the two engines are compared, since a Verilog
//! simulator's answer depends on its event order there.
//!
//! **Strict** netlists take clocks and asynchronous controls only from
//! inputs kept for that purpose, and a step changes either one of those or
//! some data inputs, never both. That leaves one right answer, so Icarus
//! Verilog, running the same cells from `simlib.v`, must agree too.
//!
//! Strict netlists also avoid two things Icarus Verilog and the Yosys
//! models get wrong, as found by this test: one input driving two controls
//! of the same flop, which races inside the model, and constant Z, which
//! Icarus does not propagate through a gate.
//!
//! The count and seed come from `FUZZ_COUNT` and `FUZZ_SEED`.

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::path::Path;
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};

use creda_core::cell::{CellKind, Class};
use creda_core::elab::elaborate;
use creda_core::ir::{BitRef, Conn, Design, Dir, Instance, Module, Net, Param, Port};
use creda_core::{Bit, Value};
use creda_hdl::verilog::write_module;
use creda_sim::{Delay, Engine, Options, Sim};

mod common;
use common::{P, Rng, shape, simlib};

/// Input changes applied to each netlist.
const STEPS: usize = 50;
/// Netlists per Icarus run.
const BATCH: usize = 20;

const LOGIC: [CellKind; 44] = {
    use CellKind::*;
    [
        Not, Pos, Neg, Buf, And, Or, Xor, Xnor, ReduceAnd, ReduceOr, ReduceXor, ReduceXnor,
        ReduceBool, LogicNot, LogicAnd, LogicOr, Shl, Shr, Sshl, Sshr, Shift, Shiftx, Lt, Le, Eq,
        Ne, Eqx, Nex, Ge, Gt, Add, Sub, Mul, Div, Mod, DivFloor, ModFloor, Slice, Concat, Mux,
        Pmux, Bmux, Demux, Tribuf,
    ]
};
const FLOPS: [CellKind; 11] = {
    use CellKind::*;
    [
        Dff, Dffe, Adff, Adffe, Aldff, Aldffe, Sdff, Sdffe, Sdffce, Dffsr, Dffsre,
    ]
};
const LATCHES: [CellKind; 4] = [
    CellKind::Sr,
    CellKind::Dlatch,
    CellKind::Adlatch,
    CellKind::Dlatchsr,
];

#[derive(Copy, Clone, PartialEq, Eq, Debug)]
enum Role {
    Data,
    Clock,
    Control,
}

struct Input {
    name: String,
    width: u32,
    role: Role,
}

/// For each step, the inputs that change and their new values.
type Steps = Vec<Vec<(usize, Value)>>;

/// A netlist and its stimulus, rebuildable from its seed.
struct Case {
    seed: u64,
    netlist: Netlist,
    steps: Steps,
}

struct Netlist {
    module: Module,
    inputs: Vec<Input>,
    /// Names of the cell outputs, which are what gets compared.
    outputs: Vec<String>,
}

struct Builder<'a> {
    r: &'a mut Rng,
    strict: bool,
    module: Module,
    inputs: Vec<Input>,
    outputs: Vec<String>,
    /// Every signal data may be taken from: first wire and width.
    signals: Vec<(u32, u32)>,
    clocks: Vec<u32>,
    /// Single wires that change only when a flop or memory does.
    stored: Vec<u32>,
    /// Control inputs for reuse: first wire, width, and whether a latch
    /// uses it. Latches and flops never share one: a latch passes its data
    /// on at once, so a flop that loads on the same input change would be
    /// reading data that is changing.
    controls: Vec<(u32, u32, bool)>,
    /// Control inputs the cell being built already uses. The Yosys flop
    /// model races when one input drives two of its controls, such as
    /// both set and clear.
    used: Vec<u32>,
    /// Flop data inputs to connect once every signal exists: instance,
    /// connection and width.
    feedback: Vec<(usize, usize, u32)>,
}

impl Builder<'_> {
    fn signal(&mut self, name: String, width: u32) -> u32 {
        let base = self.module.wire_count;
        self.module.wire_count += width;
        let bits = (base..base + width).map(BitRef::Wire).collect();
        self.module.nets.push(Net {
            name,
            bits,
            public: true,
            init: None,
            src: None,
        });
        base
    }

    fn input(&mut self, role: Role, width: u32) -> u32 {
        let name = format!("i{}", self.inputs.len());
        let base = self.signal(name.clone(), width);
        let bits = (base..base + width).map(BitRef::Wire).collect();
        self.module.ports.push(Port {
            name: name.clone(),
            dir: Dir::In,
            bits,
        });
        self.inputs.push(Input { name, width, role });
        base
    }

    /// Bits for a data input: runs taken from random signals, and now and
    /// then a few constant bits.
    fn data(&mut self, width: u32) -> Vec<BitRef> {
        let mut bits = Vec::with_capacity(width as usize);
        while (bits.len() as u32) < width {
            let left = width - bits.len() as u32;
            if self.r.chance(8) {
                for _ in 0..self.r.range(1, left.min(3)) {
                    // Icarus leaves a gate's output floating if its input
                    // has been Z since time zero, so strict netlists have
                    // no constant Z.
                    bits.push(BitRef::Const(match self.r.below(12) {
                        0 => Bit::X,
                        1 if !self.strict => Bit::Z,
                        n if n % 2 == 0 => Bit::Zero,
                        _ => Bit::One,
                    }));
                }
                continue;
            }
            let (base, source) = self.signals[self.r.below(self.signals.len() as u32) as usize];
            let take = self.r.range(1, left.min(source));
            let offset = self.r.below(source - take + 1);
            bits.extend((base + offset..base + offset + take).map(BitRef::Wire));
        }
        bits
    }

    fn clock(&mut self) -> BitRef {
        let primary = self.clocks[self.r.below(self.clocks.len() as u32) as usize];
        if self.strict || self.r.chance(60) {
            return BitRef::Wire(primary);
        }
        // Loose: a divided clock, or any logic at all.
        match self.stored.len() {
            count if count > 0 && self.r.chance(50) => {
                BitRef::Wire(self.stored[self.r.below(count as u32) as usize])
            }
            _ => self.data(1)[0],
        }
    }

    /// Bits for an asynchronous control. `steady` controls, those of
    /// latches, never come from logic, which could glitch.
    fn control(&mut self, width: u32, steady: bool) -> Vec<BitRef> {
        let reuse: Vec<u32> = self
            .controls
            .iter()
            .filter(|control| control.1 == width && control.2 == steady)
            .filter(|control| !self.used.contains(&control.0))
            .map(|control| control.0)
            .collect();
        let primary = |builder: &mut Self| -> Vec<BitRef> {
            let base = if !reuse.is_empty() && builder.r.chance(50) {
                reuse[builder.r.below(reuse.len() as u32) as usize]
            } else {
                let base = builder.input(Role::Control, width);
                builder.controls.push((base, width, steady));
                base
            };
            builder.used.push(base);
            (base..base + width).map(BitRef::Wire).collect()
        };
        if self.strict || self.r.chance(50) {
            return primary(self);
        }
        if !self.stored.is_empty() && (steady || self.r.chance(50)) {
            let count = self.stored.len() as u32;
            return (0..width)
                .map(|_| BitRef::Wire(self.stored[self.r.below(count) as usize]))
                .collect();
        }
        if steady {
            primary(self)
        } else {
            self.data(width)
        }
    }

    fn cell(&mut self, kind: CellKind) {
        let mut case = shape(kind, self.r);
        self.used.clear();
        let class = kind.class();
        let param_bits =
            |case: &common::Case, name: &str| match case.params.iter().find(|p| p.0 == name) {
                Some((_, P::Bits(value))) => value.clone(),
                _ => panic!("no parameter {name}"),
            };
        if kind == CellKind::MemV2 {
            // Write ports with no clock write whenever anything changes,
            // which no two simulators order alike.
            for (name, value) in &mut case.params {
                if *name == "WR_CLK_ENABLE"
                    && let P::Bits(bits) = value
                {
                    *bits = Value::filled(bits.width(), Bit::One);
                }
            }
        }

        let index = self.module.instances.len();
        let mut conns = Vec::new();
        for &(port, width) in &case.inputs {
            let bits = match (class, port) {
                (_, "CLK") => vec![self.clock()],
                (Class::Memory, "RD_CLK" | "WR_CLK") => (0..width).map(|_| self.clock()).collect(),
                (Class::Memory, "RD_ARST" | "RD_SRST") => {
                    // The Yosys model cannot reset a read port that has
                    // no clock.
                    let clocked = param_bits(&case, "RD_CLK_ENABLE");
                    let bits = if port == "RD_ARST" {
                        self.control(width, false)
                    } else {
                        self.data(width)
                    };
                    bits.into_iter()
                        .enumerate()
                        .map(|(port, bit)| match clocked.bit(port as u32) {
                            Bit::One => bit,
                            _ => BitRef::Const(Bit::Zero),
                        })
                        .collect()
                }
                (Class::Flop, "ARST" | "ALOAD" | "SET" | "CLR") => self.control(width, false),
                (Class::Latch, "EN" | "ARST" | "SET" | "CLR") => self.control(width, true),
                (Class::Flop, "D") if self.r.chance(50) => {
                    self.feedback.push((index, conns.len(), width));
                    Vec::new()
                }
                _ => self.data(width),
            };
            conns.push(Conn {
                port: port.into(),
                dir: Some(Dir::In),
                bits,
            });
        }

        let (port, width) = case.output;
        let name = format!("w{index}");
        let base = self.signal(name.clone(), width);
        conns.push(Conn {
            port: port.into(),
            dir: Some(Dir::Out),
            bits: (base..base + width).map(BitRef::Wire).collect(),
        });
        self.outputs.push(name);
        self.signals.push((base, width));
        if matches!(class, Class::Flop | Class::Memory) {
            self.stored.extend(base..base + width);
        }

        let params: BTreeMap<String, Param> = case
            .params
            .iter()
            .map(|(name, value)| {
                let value = match value {
                    P::Number(number) => Value::from_u64(32, u64::from(*number)),
                    P::Bits(value) => value.clone(),
                };
                ((*name).to_owned(), Param::Bits(value))
            })
            .collect();
        self.module.instances.push(Instance {
            name: format!("c{index}"),
            kind: kind.name().into(),
            public: true,
            params,
            conns,
            src: None,
        });
    }
}

fn netlist(name: &str, r: &mut Rng, strict: bool) -> Netlist {
    let mut builder = Builder {
        r,
        strict,
        module: Module {
            name: name.into(),
            ..Module::default()
        },
        inputs: Vec::new(),
        outputs: Vec::new(),
        signals: Vec::new(),
        clocks: Vec::new(),
        stored: Vec::new(),
        controls: Vec::new(),
        used: Vec::new(),
        feedback: Vec::new(),
    };
    for _ in 0..builder.r.range(2, 5) {
        let width = builder.r.width().min(70);
        let base = builder.input(Role::Data, width);
        builder.signals.push((base, width));
    }
    for _ in 0..2 {
        let clock = builder.input(Role::Clock, 1);
        builder.clocks.push(clock);
    }
    for _ in 0..builder.r.range(6, 36) {
        let kind = match builder.r.below(100) {
            0..=64 => match LOGIC[builder.r.below(LOGIC.len() as u32) as usize] {
                // A tristate buffer that is never enabled is such a
                // constant Z too.
                CellKind::Tribuf if strict => CellKind::Mux,
                kind => kind,
            },
            65..=87 => FLOPS[builder.r.below(FLOPS.len() as u32) as usize],
            88..=93 => LATCHES[builder.r.below(LATCHES.len() as u32) as usize],
            _ => CellKind::MemV2,
        };
        builder.cell(kind);
    }
    // Flop inputs left open may come from anywhere, including later cells.
    for (instance, conn, width) in std::mem::take(&mut builder.feedback) {
        builder.module.instances[instance].conns[conn].bits = builder.data(width);
    }
    Netlist {
        module: builder.module,
        inputs: builder.inputs,
        outputs: builder.outputs,
    }
}

/// The inputs that change in each step, with their new values.
fn stimulus(netlist: &Netlist, r: &mut Rng, strict: bool) -> Steps {
    let mut current: Vec<Value> = netlist
        .inputs
        .iter()
        .map(|input| Value::filled(input.width, Bit::X))
        .collect();
    let next = |r: &mut Rng, input: &Input, now: &Value| -> Value {
        match input.role {
            // A clock toggles, and is rarely unknown, never floating.
            Role::Clock if r.chance(5) => Value::filled(1, Bit::X),
            Role::Clock if now.is_known() => Value::from_u64(1, 1 - now.to_u64().unwrap()),
            Role::Clock => r.known(1),
            _ if r.chance(80) => r.known(input.width),
            _ => r.value(input.width),
        }
    };
    let data: Vec<usize> = (0..netlist.inputs.len())
        .filter(|&input| netlist.inputs[input].role == Role::Data)
        .collect();
    let other: Vec<usize> = (0..netlist.inputs.len())
        .filter(|&input| netlist.inputs[input].role != Role::Data)
        .collect();

    (0..STEPS)
        .map(|step| {
            let chosen: Vec<usize> = if !strict {
                (0..netlist.inputs.len()).filter(|_| r.chance(35)).collect()
            } else if step == 0 {
                // Give the data inputs values first, then the others one
                // at a time.
                data.clone()
            } else if step <= other.len() {
                vec![other[step - 1]]
            } else if r.chance(55) {
                vec![other[r.below(other.len() as u32) as usize]]
            } else {
                data.iter().copied().filter(|_| r.chance(60)).collect()
            };
            chosen
                .into_iter()
                .map(|input| {
                    current[input] = next(r, &netlist.inputs[input], &current[input]);
                    (input, current[input].clone())
                })
                .collect()
        })
        .collect()
}

/// One simulation of a netlist, driven a step at a time.
struct Runner {
    flat: creda_core::netlist::Netlist,
    sim: Sim,
    /// The port signal of each input, and the parts of each output.
    inputs: Vec<creda_core::netlist::SignalId>,
    outputs: Vec<Vec<creda_core::netlist::Part>>,
    options: Options,
}

impl Runner {
    fn new(netlist: &Netlist, options: Options) -> Runner {
        let design = Design {
            modules: vec![netlist.module.clone()],
            top: 0,
        };
        let flat = elaborate(&design).unwrap();
        let sim = Sim::new(&flat, options).unwrap();
        let inputs = netlist
            .inputs
            .iter()
            .map(|input| {
                let port = flat
                    .ports
                    .iter()
                    .find(|port| port.name == input.name)
                    .unwrap();
                port.signal.unwrap()
            })
            .collect();
        let outputs = netlist
            .outputs
            .iter()
            .map(|name| {
                flat.nets
                    .iter()
                    .find(|net| net.name == *name)
                    .unwrap()
                    .parts
                    .clone()
            })
            .collect();
        Runner {
            flat,
            sim,
            inputs,
            outputs,
            options,
        }
    }

    /// A second simulation of the same netlist, at power-up.
    fn fresh(&self) -> Sim {
        Sim::new(&self.flat, self.options).unwrap()
    }

    /// Applies one step and returns every cell output. With unit delay,
    /// time moves on two units.
    fn step(&mut self, changes: &[(usize, Value)]) -> Vec<String> {
        for (input, value) in changes {
            self.sim.poke(self.inputs[*input], value.clone());
        }
        match self.options.delay {
            Delay::Zero => self.sim.settle().unwrap(),
            // Too short for the changes to work through, so that a
            // snapshot catches some still on their way.
            Delay::Unit => self.sim.advance(self.sim.time() + 2).unwrap(),
        }
        self.outputs
            .iter()
            .map(|parts| self.sim.read(parts).to_string())
            .collect()
    }
}

/// Runs one engine and returns every cell output after every step.
fn simulate(netlist: &Netlist, steps: &[Vec<(usize, Value)>], engine: Engine) -> Vec<Vec<String>> {
    let mut runner = Runner::new(
        netlist,
        Options {
            engine,
            ..Options::default()
        },
    );
    steps.iter().map(|changes| runner.step(changes)).collect()
}

/// Runs a batch of netlists under Icarus Verilog.
fn icarus(tag: &str, batch: &[Case]) -> Vec<Vec<Vec<String>>> {
    let mut verilog = String::from("`timescale 1ns/1ps\n");
    let mut tb = String::from("module tb;\n");
    let mut drive = String::from("initial begin\n#1;\n");
    for (index, Case { netlist, steps, .. }) in batch.iter().enumerate() {
        verilog.push_str(&write_module(&netlist.module).unwrap());
        let ports: Vec<String> = netlist
            .inputs
            .iter()
            .map(|input| {
                writeln!(tb, "reg [{}:0] n{index}_{};", input.width - 1, input.name).unwrap();
                format!(".{0}(n{index}_{0})", input.name)
            })
            .collect();
        writeln!(
            tb,
            "{} d{index} ({});",
            netlist.module.name,
            ports.join(", ")
        )
        .unwrap();
        let format = vec!["%b"; netlist.outputs.len()].join(" ");
        let outputs: Vec<String> = netlist
            .outputs
            .iter()
            .map(|name| format!("d{index}.{name}"))
            .collect();
        for changes in steps {
            for (input, value) in changes {
                let name = &netlist.inputs[*input].name;
                write!(drive, "n{index}_{name} = {}'b{value}; ", value.width()).unwrap();
            }
            writeln!(drive, "#1 $display(\"{format}\", {});", outputs.join(", ")).unwrap();
        }
    }
    verilog.push_str(&tb);
    verilog.push_str(&drive);
    verilog.push_str("$finish;\nend\nendmodule\n");

    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join("fuzz");
    std::fs::create_dir_all(&dir).unwrap();
    let (source, compiled) = (dir.join(format!("{tag}.v")), dir.join(format!("{tag}.vvp")));
    std::fs::write(&source, verilog).unwrap();
    let compile = Command::new("iverilog")
        .args(["-g2012", "-DSIMLIB_MEMDELAY=0", "-s", "tb", "-o"])
        .arg(&compiled)
        .arg(&source)
        .arg(simlib())
        .output()
        .expect("iverilog must be installed");
    assert!(
        compile.status.success(),
        "iverilog failed on {}:\n{}",
        source.display(),
        String::from_utf8_lossy(&compile.stderr)
    );
    let run = Command::new("timeout")
        .args(["300", "vvp", "-n"])
        .arg(&compiled)
        .output()
        .unwrap();
    assert!(
        run.status.success(),
        "vvp failed or timed out on {}",
        compiled.display()
    );
    let stdout = String::from_utf8_lossy(&run.stdout);
    let mut lines = stdout
        .lines()
        .filter(|line| line.chars().all(|c| "01xz ".contains(c)));
    batch
        .iter()
        .map(|case| {
            let steps = &case.steps;
            let rows = steps.iter().map(|_| {
                let line = lines.next().expect("one line per step");
                line.split(' ').map(str::to_owned).collect()
            });
            rows.collect()
        })
        .collect()
}

/// Fails, describing the first difference between two runs of a netlist.
fn agree(
    what: &str,
    netlist: &Netlist,
    steps: &[Vec<(usize, Value)>],
    (left_name, left): (&str, &[Vec<String>]),
    (right_name, right): (&str, &[Vec<String>]),
) {
    for (step, (ours, theirs)) in left.iter().zip(right).enumerate() {
        let Some(output) = (0..ours.len()).find(|&output| ours[output] != theirs[output]) else {
            continue;
        };
        let name = &netlist.outputs[output];
        let cell = &netlist.module.instances[output];
        let mut report = format!(
            "{what}: step {step}: output {name} of {} cell `{}`\n  {left_name:<7} {}\n  {right_name:<7} {}\n",
            cell.kind, cell.name, ours[output], theirs[output]
        );
        for other in
            (0..ours.len()).filter(|&other| other != output && ours[other] != theirs[other])
        {
            writeln!(report, "  also differs: {}", netlist.outputs[other]).unwrap();
        }
        if step > 0 {
            writeln!(
                report,
                "  the step before, {name} was {}",
                left[step - 1][output]
            )
            .unwrap();
        }
        for (input, value) in &steps[step] {
            writeln!(
                report,
                "  this step set {} = {value:?}",
                netlist.inputs[*input].name
            )
            .unwrap();
        }
        writeln!(report, "{}", write_module(&netlist.module).unwrap()).unwrap();
        panic!("{report}");
    }
}

fn setting(name: &str, default: u64) -> u64 {
    std::env::var(name)
        .ok()
        .and_then(|text| text.parse().ok())
        .unwrap_or(default)
}

/// Builds `count` netlists with stimulus, each from its own seed so that
/// any one can be rebuilt alone.
fn generate(count: u64, strict: bool) -> Vec<Case> {
    let first = setting("FUZZ_SEED", 1);
    (first..first + count)
        .map(|seed| {
            let mut rng = Rng(seed.wrapping_mul(0x2545_f491_4f6c_dd1d) ^ u64::from(strict));
            let netlist = netlist(&format!("m{seed}"), &mut rng, strict);
            let steps = stimulus(&netlist, &mut rng, strict);
            Case {
                seed,
                netlist,
                steps,
            }
        })
        .collect()
}

/// Runs `check` on equal shares of `work`, one share per processor.
fn in_parallel<T: Sync>(work: &[T], check: impl Fn(&T) + Sync) {
    let threads = std::thread::available_parallelism().map_or(4, usize::from);
    std::thread::scope(|scope| {
        for share in work.chunks(work.len().div_ceil(threads).max(1)) {
            scope.spawn(|| share.iter().for_each(&check));
        }
    });
}

/// Counts of what the netlists did, to show the comparison means
/// something: most outputs known, and outputs changing.
#[derive(Default)]
struct Activity {
    samples: AtomicU64,
    known: AtomicU64,
    changed: AtomicU64,
    cells: AtomicU64,
}

impl Activity {
    fn add(&self, case: &Case, outputs: &[Vec<String>]) {
        let mut previous: Option<&Vec<String>> = None;
        for row in outputs {
            for (index, value) in row.iter().enumerate() {
                self.samples.fetch_add(1, Ordering::Relaxed);
                if !value.contains(['x', 'z']) {
                    self.known.fetch_add(1, Ordering::Relaxed);
                }
                if previous.is_some_and(|previous| previous[index] != *value) {
                    self.changed.fetch_add(1, Ordering::Relaxed);
                }
            }
            previous = Some(row);
        }
        self.cells
            .fetch_add(case.netlist.outputs.len() as u64, Ordering::Relaxed);
    }

    /// Prints a summary and fails if the netlists were mostly idle.
    fn report(&self, what: &str, netlists: usize) {
        let get = |counter: &AtomicU64| counter.load(Ordering::Relaxed);
        let (samples, known, changed) = (get(&self.samples), get(&self.known), get(&self.changed));
        println!(
            "{what}: {netlists} netlists, {} cells, {samples} output values compared, \
             {}% fully known, {}% changed from the step before",
            get(&self.cells),
            100 * known / samples.max(1),
            100 * changed / samples.max(1)
        );
        assert!(
            known * 4 > samples,
            "{what}: too few outputs are known for the comparison to mean much"
        );
        assert!(
            changed * 20 > samples,
            "{what}: too few outputs change for the comparison to mean much"
        );
    }
}

/// All three engines on one case; returns the event engine's outputs.
fn engines_agree(what: &str, case: &Case) -> Vec<Vec<String>> {
    let event = simulate(&case.netlist, &case.steps, Engine::Event);
    for (name, engine) in [("level", Engine::Level), ("fast", Engine::Fast)] {
        let other = simulate(&case.netlist, &case.steps, engine);
        agree(
            what,
            &case.netlist,
            &case.steps,
            ("event", &event),
            (name, &other),
        );
    }
    event
}

#[test]
fn loose_netlists_run_the_same_on_every_engine() {
    let cases = generate(setting("FUZZ_COUNT", 300), false);
    let activity = Activity::default();
    in_parallel(&cases, |case| {
        let event = engines_agree(&format!("loose netlist, FUZZ_SEED={}", case.seed), case);
        activity.add(case, &event);
    });
    activity.report("loose", cases.len());
}

#[test]
#[ignore = "needs iverilog and yosys; run with `cargo xtask fuzz`"]
fn strict_netlists_run_the_same_everywhere() {
    let cases = generate(setting("FUZZ_COUNT", 200), true);
    let batches: Vec<&[Case]> = cases.chunks(BATCH).collect();
    let activity = Activity::default();
    in_parallel(&batches, |batch| {
        let reference = icarus(&format!("strict_{}", batch[0].seed), batch);
        for (case, reference) in batch.iter().zip(&reference) {
            let what = format!("strict netlist, FUZZ_SEED={}", case.seed);
            let event = engines_agree(&what, case);
            agree(
                &what,
                &case.netlist,
                &case.steps,
                ("event", &event),
                ("icarus", reference),
            );
            activity.add(case, &event);
        }
    });
    activity.report("strict", cases.len());
}

/// Takes a snapshot partway through, runs on, goes back, and requires
/// everything after to be what an uninterrupted run gives. The snapshot
/// is also restored into a simulation that has only just been built.
#[test]
fn a_restored_snapshot_resumes_exactly() {
    let cases = generate(setting("FUZZ_COUNT", 300), false);
    let modes = [
        Options {
            engine: Engine::Event,
            ..Options::default()
        },
        Options {
            engine: Engine::Level,
            ..Options::default()
        },
        Options {
            engine: Engine::Fast,
            ..Options::default()
        },
        Options {
            engine: Engine::Event,
            delay: Delay::Unit,
            ..Options::default()
        },
    ];
    let points = AtomicU64::new(0);
    in_parallel(&cases, |case| {
        let mut rng = Rng(case.seed ^ 0x5eed);
        for options in modes {
            let what = format!("FUZZ_SEED={} {options:?}", case.seed);
            let straight: Vec<Vec<String>> = {
                let mut runner = Runner::new(&case.netlist, options);
                case.steps
                    .iter()
                    .map(|changes| runner.step(changes))
                    .collect()
            };

            let at = rng.below(STEPS as u32) as usize;
            let ahead = (at + rng.range(1, 10) as usize).min(STEPS);
            let mut runner = Runner::new(&case.netlist, options);
            for changes in &case.steps[..at] {
                runner.step(changes);
            }
            let snapshot = runner.sim.snapshot();
            for changes in &case.steps[at..ahead] {
                runner.step(changes);
            }

            // Back in the same simulation.
            runner.sim.restore(&snapshot).unwrap();
            assert_eq!(
                runner.sim.snapshot(),
                snapshot,
                "{what}: restore then snapshot"
            );
            let resumed: Vec<Vec<String>> = case.steps[at..]
                .iter()
                .map(|changes| runner.step(changes))
                .collect();
            assert_eq!(resumed, straight[at..], "{what}: resumed from step {at}");

            // And in a new one.
            runner.sim = runner.fresh();
            runner.sim.restore(&snapshot).unwrap();
            let resumed: Vec<Vec<String>> = case.steps[at..]
                .iter()
                .map(|changes| runner.step(changes))
                .collect();
            assert_eq!(
                resumed,
                straight[at..],
                "{what}: resumed in a new simulation from step {at}"
            );
            points.fetch_add(1, Ordering::Relaxed);
        }
    });
    println!(
        "snapshots: resumed exactly from {} random points",
        points.load(Ordering::Relaxed)
    );
}

#[test]
fn a_snapshot_of_another_design_is_refused() {
    let cases = generate(2, false);
    let options = Options::default();
    let first = Runner::new(&cases[0].netlist, options);
    let mut second = Runner::new(&cases[1].netlist, options);
    let error = second.sim.restore(&first.sim.snapshot()).unwrap_err();
    assert!(error.to_string().contains("different design"), "{error}");
}
