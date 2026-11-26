//! Conformance of every cell kernel against the cell's own model in Yosys
//! `simlib.v`, run under Icarus Verilog.
//!
//! For each cell type this generates random parameter sets and random
//! 4-state input sequences, runs them through the Yosys model, and requires
//! the kernel to give the same output after every step.
//!
//! These tests need `iverilog` and Yosys installed, so they are ignored by
//! default. Run them with `cargo xtask conform`.

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::process::Command;

use creda_core::cell::{CellKind, Class};
use creda_core::ir::Param;
use creda_core::{Bit, Value};
use creda_sim::Kernel;

/// Parameter sets per cell type, and input vectors per parameter set.
const CASES: usize = 100;
const VECTORS: usize = 400;

/// SplitMix64: small, fast, and the same on every machine.
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    }

    /// A number in `0..bound`.
    fn below(&mut self, bound: u32) -> u32 {
        (self.next() % u64::from(bound)) as u32
    }

    /// A number in `low..=high`.
    fn range(&mut self, low: u32, high: u32) -> u32 {
        low + self.below(high - low + 1)
    }

    fn chance(&mut self, percent: u32) -> bool {
        self.below(100) < percent
    }

    fn flag(&mut self) -> u32 {
        self.below(2)
    }

    /// A signal width: mostly small, sometimes past one and two words.
    fn width(&mut self) -> u32 {
        match self.below(10) {
            0..=4 => self.range(1, 8),
            5..=7 => self.range(9, 40),
            _ => self.range(41, 130),
        }
    }

    fn known(&mut self, width: u32) -> Value {
        Value::from_bits((0..width).map(|_| {
            if self.flag() == 1 {
                Bit::One
            } else {
                Bit::Zero
            }
        }))
    }

    /// Mostly known bits with some X and Z.
    fn mixed(&mut self, width: u32) -> Value {
        Value::from_bits((0..width).map(|_| match self.below(20) {
            0 | 1 => Bit::X,
            2 => Bit::Z,
            n if n % 2 == 0 => Bit::One,
            _ => Bit::Zero,
        }))
    }

    /// A value worth testing: often a corner, often fully known.
    fn value(&mut self, width: u32) -> Value {
        match self.below(20) {
            0 => Value::zeros(width),
            1 => Value::filled(width, Bit::One),
            2 => Value::from_u64(width, 1),
            3 => {
                let mut value = Value::zeros(width);
                value.set_bit(width - 1, Bit::One);
                value
            }
            4 => {
                let mut value = Value::filled(width, Bit::One);
                value.set_bit(width - 1, Bit::Zero);
                value
            }
            5 => Value::filled(width, Bit::X),
            6..=9 => self.mixed(width),
            _ => self.known(width),
        }
    }

    /// A small known number, such as a sensible shift amount.
    fn small(&mut self, width: u32, bound: u32) -> Value {
        Value::from_u64(width, self.below(bound.max(1)).into())
    }
}

/// A parameter as both the kernel and the Verilog instance take it.
#[derive(Clone)]
enum P {
    Number(u32),
    Bits(Value),
}

/// One instance of a cell: parameters and port widths.
struct Case {
    params: Vec<(&'static str, P)>,
    inputs: Vec<(&'static str, u32)>,
    output: (&'static str, u32),
}

impl Case {
    fn param(&self, name: &str) -> u32 {
        match self.params.iter().find(|(param, _)| *param == name) {
            Some((_, P::Number(number))) => *number,
            _ => panic!("no numeric parameter {name}"),
        }
    }
}

fn number(name: &'static str, value: u32) -> (&'static str, P) {
    (name, P::Number(value))
}

fn bits(name: &'static str, value: Value) -> (&'static str, P) {
    (name, P::Bits(value))
}

fn shape(kind: CellKind, r: &mut Rng) -> Case {
    use CellKind as K;
    match kind {
        K::Not
        | K::Pos
        | K::Neg
        | K::ReduceAnd
        | K::ReduceOr
        | K::ReduceXor
        | K::ReduceXnor
        | K::ReduceBool
        | K::LogicNot => {
            let (a, y) = (r.width(), r.width());
            Case {
                params: vec![
                    number("A_SIGNED", r.flag()),
                    number("A_WIDTH", a),
                    number("Y_WIDTH", y),
                ],
                inputs: vec![("A", a)],
                output: ("Y", y),
            }
        }
        K::Buf => {
            let width = r.width();
            Case {
                params: vec![number("WIDTH", width)],
                inputs: vec![("A", width)],
                output: ("Y", width),
            }
        }
        K::Slice => {
            let (a, y) = (r.width(), r.width());
            Case {
                params: vec![
                    number("OFFSET", r.below(a + 4)),
                    number("A_WIDTH", a),
                    number("Y_WIDTH", y),
                ],
                inputs: vec![("A", a)],
                output: ("Y", y),
            }
        }
        K::Concat => {
            let (a, b) = (r.width(), r.width());
            Case {
                params: vec![number("A_WIDTH", a), number("B_WIDTH", b)],
                inputs: vec![("A", a), ("B", b)],
                output: ("Y", a + b),
            }
        }
        K::Mux => {
            let width = r.width();
            Case {
                params: vec![number("WIDTH", width)],
                inputs: vec![("A", width), ("B", width), ("S", 1)],
                output: ("Y", width),
            }
        }
        K::Pmux => {
            let (width, selects) = (r.range(1, 40), r.range(1, 6));
            Case {
                params: vec![number("WIDTH", width), number("S_WIDTH", selects)],
                inputs: vec![("A", width), ("B", width * selects), ("S", selects)],
                output: ("Y", width),
            }
        }
        K::Bmux | K::Demux => {
            let (width, selects) = (r.range(1, 12), r.range(1, 4));
            let (narrow, wide) = (width, width << selects);
            let (a, y) = if kind == K::Bmux {
                (wide, narrow)
            } else {
                (narrow, wide)
            };
            Case {
                params: vec![number("WIDTH", width), number("S_WIDTH", selects)],
                inputs: vec![("A", a), ("S", selects)],
                output: ("Y", y),
            }
        }
        K::Tribuf => {
            let width = r.width();
            Case {
                params: vec![number("WIDTH", width)],
                inputs: vec![("A", width), ("EN", 1)],
                output: ("Y", width),
            }
        }

        K::Dff
        | K::Dffe
        | K::Adff
        | K::Adffe
        | K::Aldff
        | K::Aldffe
        | K::Sdff
        | K::Sdffe
        | K::Sdffce
        | K::Dffsr
        | K::Dffsre
        | K::Sr
        | K::Dlatch
        | K::Adlatch
        | K::Dlatchsr => {
            let widest = if r.chance(15) { 70 } else { 12 };
            let width = r.range(1, widest);
            let mut params = vec![number("WIDTH", width)];
            let mut inputs = Vec::new();
            if kind.class() == Class::Flop {
                params.push(number("CLK_POLARITY", r.flag()));
                inputs.push(("CLK", 1));
            }
            if matches!(
                kind,
                K::Dffe
                    | K::Adffe
                    | K::Aldffe
                    | K::Sdffe
                    | K::Sdffce
                    | K::Dffsre
                    | K::Dlatch
                    | K::Adlatch
                    | K::Dlatchsr
            ) {
                params.push(number("EN_POLARITY", r.flag()));
                inputs.push(("EN", 1));
            }
            if matches!(kind, K::Adff | K::Adffe | K::Adlatch) {
                params.push(number("ARST_POLARITY", r.flag()));
                params.push(bits("ARST_VALUE", r.value(width)));
                inputs.push(("ARST", 1));
            }
            if matches!(kind, K::Sdff | K::Sdffe | K::Sdffce) {
                params.push(number("SRST_POLARITY", r.flag()));
                params.push(bits("SRST_VALUE", r.value(width)));
                inputs.push(("SRST", 1));
            }
            if matches!(kind, K::Aldff | K::Aldffe) {
                params.push(number("ALOAD_POLARITY", r.flag()));
                inputs.extend([("ALOAD", 1), ("AD", width)]);
            }
            if matches!(kind, K::Dffsr | K::Dffsre | K::Sr | K::Dlatchsr) {
                params.push(number("SET_POLARITY", r.flag()));
                params.push(number("CLR_POLARITY", r.flag()));
                inputs.extend([("SET", width), ("CLR", width)]);
            }
            if kind != K::Sr {
                inputs.push(("D", width));
            }
            Case {
                params,
                inputs,
                output: ("Q", width),
            }
        }

        K::MemV2 => {
            let size = r.range(1, 12);
            // Sometimes more address bits than needed, to go out of range.
            let abits = (32 - (size - 1).leading_zeros()).max(1) + r.below(2);
            let width = r.range(1, 10);
            let (rd, wr) = (r.range(1, 3), r.range(1, 2));
            let init = if r.chance(30) {
                Value::filled(size * width, Bit::X)
            } else {
                r.mixed(size * width)
            };
            Case {
                params: vec![
                    number("SIZE", size),
                    number("OFFSET", if r.chance(30) { r.range(1, 3) } else { 0 }),
                    number("ABITS", abits),
                    number("WIDTH", width),
                    bits("INIT", init),
                    number("RD_PORTS", rd),
                    bits("RD_CLK_ENABLE", r.known(rd)),
                    bits("RD_CLK_POLARITY", r.known(rd)),
                    bits("RD_TRANSPARENCY_MASK", r.known(rd * wr)),
                    bits(
                        "RD_COLLISION_X_MASK",
                        if r.chance(25) {
                            r.known(rd * wr)
                        } else {
                            Value::zeros(rd * wr)
                        },
                    ),
                    bits("RD_WIDE_CONTINUATION", Value::zeros(rd)),
                    bits("RD_CE_OVER_SRST", r.known(rd)),
                    bits("RD_ARST_VALUE", r.mixed(rd * width)),
                    bits("RD_SRST_VALUE", r.mixed(rd * width)),
                    bits("RD_INIT_VALUE", r.mixed(rd * width)),
                    number("WR_PORTS", wr),
                    bits("WR_CLK_ENABLE", r.known(wr)),
                    bits("WR_CLK_POLARITY", r.known(wr)),
                    bits("WR_PRIORITY_MASK", Value::zeros(wr * wr)),
                    bits("WR_WIDE_CONTINUATION", Value::zeros(wr)),
                ],
                inputs: vec![
                    ("RD_CLK", rd),
                    ("RD_EN", rd),
                    ("RD_ARST", rd),
                    ("RD_SRST", rd),
                    ("RD_ADDR", rd * abits),
                    ("WR_CLK", wr),
                    ("WR_EN", wr * width),
                    ("WR_ADDR", wr * abits),
                    ("WR_DATA", wr * width),
                ],
                output: ("RD_DATA", rd * width),
            }
        }

        K::Join | K::Resolve => unreachable!("not Yosys cells; see the unit tests"),

        // Every remaining cell is a two input operator.
        _ => {
            let (mut a, mut b, mut y) = (r.width(), r.width(), r.width());
            match kind {
                // Keep exponents small enough to compute.
                K::Pow => (a, b, y) = (a.min(40), r.range(1, 6), y.min(70)),
                // Icarus Verilog returns 0 for an unsigned division wider
                // than 64 bits whose dividend has its top bit set. The wide
                // path is tested against native arithmetic instead.
                K::Div | K::Mod | K::DivFloor | K::ModFloor => {
                    (a, b, y) = (a.min(64), b.min(64), y.min(64));
                }
                K::Shl | K::Shr | K::Sshl | K::Sshr | K::Shift | K::Shiftx => b = r.range(1, 10),
                _ => {}
            }
            Case {
                params: vec![
                    number("A_SIGNED", r.flag()),
                    number("B_SIGNED", r.flag()),
                    number("A_WIDTH", a),
                    number("B_WIDTH", b),
                    number("Y_WIDTH", y),
                ],
                inputs: vec![("A", a), ("B", b)],
                output: ("Y", y),
            }
        }
    }
}

/// The next input vector for a cell, in the order of `case.inputs`.
fn stimulus(kind: CellKind, case: &Case, r: &mut Rng, prev: Option<&Vec<Value>>) -> Vec<Value> {
    use CellKind as K;
    let fresh = |r: &mut Rng, width: u32| {
        if r.chance(60) {
            r.known(width)
        } else {
            r.value(width)
        }
    };

    if kind.class() != Class::Comb {
        // Stateful cells change one input per step. When several inputs
        // of the Yosys model change in the same instant, its result
        // depends on the order the simulator processes them in, so only
        // single changes have one right answer. Inputs start as X and are
        // given values one at a time, the clock last.
        let unknown: Vec<Value> = case
            .inputs
            .iter()
            .map(|&(_, width)| Value::filled(width, Bit::X))
            .collect();
        let mut next = prev.cloned().unwrap_or(unknown);
        let clock = case.inputs.iter().position(|(port, _)| *port == "CLK");
        let unset = next
            .iter()
            .rposition(|value| value.bits().all(|bit| bit == Bit::X));
        let index = match (unset, clock) {
            (Some(unset), _) if r.chance(90) => unset,
            (_, Some(clock)) if r.chance(35) => clock,
            _ => r.below(case.inputs.len() as u32) as usize,
        };
        let (port, width) = case.inputs[index];
        next[index] = if width == 1 && next[index].is_known() && r.chance(80) {
            invert(&next[index])
        } else if r.chance(85) {
            r.known(width)
        } else {
            r.mixed(width)
        };
        if kind == K::MemV2 {
            tame_memory(case, port, &mut next[index]);
        }
        return next;
    }

    let mut values: Vec<Value> = case
        .inputs
        .iter()
        .map(|&(_, width)| fresh(r, width))
        .collect();
    match kind {
        K::Shl | K::Shr | K::Sshl | K::Sshr | K::Shift | K::Shiftx if r.chance(70) => {
            let reach = case.inputs[0].1.max(case.output.1) + 2;
            values[1] = r.small(case.inputs[1].1, reach);
            if matches!(kind, K::Shift | K::Shiftx) && case.param("B_SIGNED") == 1 && r.chance(40) {
                values[1] = negate(&values[1]);
            }
        }
        K::Eq | K::Ne | K::Eqx | K::Nex | K::Lt | K::Le | K::Ge | K::Gt if r.chance(25) => {
            // Make the sides equal, as far as their widths allow.
            let a = values[0].clone();
            values[1] = Value::from_bits(
                (0..case.inputs[1].1).map(|i| if i < a.width() { a.bit(i) } else { Bit::Zero }),
            );
        }
        K::Mux | K::Tribuf if r.chance(80) => {
            let select = values.len() - 1;
            values[select] = r.known(1);
        }
        K::Pmux => {
            // One-hot, none, or anything.
            let selects = case.inputs[2].1;
            values[2] = match r.below(10) {
                0..=4 => {
                    let mut hot = Value::zeros(selects);
                    hot.set_bit(r.below(selects), Bit::One);
                    hot
                }
                5 => Value::zeros(selects),
                _ => r.mixed(selects),
            };
        }
        K::Bmux | K::Demux if r.chance(70) => values[1] = r.known(case.inputs[1].1),
        K::Pow => {
            if r.chance(60) {
                values[0] = r.small(case.inputs[0].1, 12);
                if case.param("A_SIGNED") == 1 && r.chance(40) {
                    values[0] = negate(&values[0]);
                }
            }
            // Negative exponents are left to the unit tests: Icarus Verilog
            // does not follow the IEEE 1364 table for them consistently.
            let top = case.inputs[1].1 - 1;
            if case.param("B_SIGNED") == 1 && values[1].bit(top) == Bit::One {
                values[1].set_bit(top, Bit::Zero);
            }
        }
        _ => {}
    }
    values
}

/// Keeps a memory input inside what the Yosys model can simulate. The
/// model retriggers itself forever when a clock is Z, and when a read port
/// with no clock has a reset active, which Yosys never generates.
fn tame_memory(case: &Case, port: &str, value: &mut Value) {
    let clocked = match case
        .params
        .iter()
        .find(|(param, _)| *param == "RD_CLK_ENABLE")
    {
        Some((_, P::Bits(bits))) => bits.clone(),
        _ => panic!("no parameter RD_CLK_ENABLE"),
    };
    for bit in 0..value.width() {
        match port {
            "RD_CLK" | "WR_CLK" if value.bit(bit) == Bit::Z => value.set_bit(bit, Bit::X),
            "RD_ARST" | "RD_SRST" if clocked.bit(bit) == Bit::Zero => value.set_bit(bit, Bit::Zero),
            _ => {}
        }
    }
}

fn invert(value: &Value) -> Value {
    Value::from_bits(value.bits().map(|bit| match bit {
        Bit::Zero => Bit::One,
        Bit::One => Bit::Zero,
        other => other,
    }))
}

/// Two's complement negation of a known value.
fn negate(value: &Value) -> Value {
    let mut carry = true;
    Value::from_bits(value.bits().map(|bit| {
        let inverted = bit == Bit::Zero;
        let sum = inverted ^ carry;
        carry = inverted && carry;
        if sum { Bit::One } else { Bit::Zero }
    }))
}

fn literal(value: &Value) -> String {
    format!("{}'b{value}", value.width())
}

/// A Verilog identifier for a Yosys cell type, which starts with `$`.
fn escaped(kind: CellKind) -> String {
    format!("\\{} ", kind.name())
}

fn simlib() -> PathBuf {
    let datdir = Command::new("yosys-config")
        .arg("--datdir")
        .output()
        .ok()
        .filter(|output| output.status.success())
        .map(|output| String::from_utf8_lossy(&output.stdout).trim().to_owned())
        .unwrap_or_else(|| "/usr/share/yosys".into());
    Path::new(&datdir).join("simlib.v")
}

fn conform(kind: CellKind) {
    // The same seed every run, different for every cell type.
    let mut rng = Rng(0xc4ed_a000 + kind as u64);
    let cases: Vec<Case> = (0..CASES).map(|_| shape(kind, &mut rng)).collect();

    // The testbench: one instance per case, driven one vector at a time,
    // printing the output after each.
    let mut verilog = String::from("`timescale 1ns/1ps\nmodule tb;\n");
    let mut drive = String::from("initial begin\n#1;\n");
    let mut all_vectors: Vec<Vec<Vec<Value>>> = Vec::new();
    for (index, case) in cases.iter().enumerate() {
        for (port, width) in &case.inputs {
            writeln!(verilog, "reg [{}:0] c{index}_{port};", width - 1).unwrap();
        }
        writeln!(verilog, "wire [{}:0] c{index}_out;", case.output.1 - 1).unwrap();
        let params: Vec<String> = case
            .params
            .iter()
            .map(|(name, value)| match value {
                P::Number(number) => format!(".{name}({number})"),
                P::Bits(value) => format!(".{name}({})", literal(value)),
            })
            .collect();
        let mut ports: Vec<String> = case
            .inputs
            .iter()
            .map(|(port, _)| format!(".{port}(c{index}_{port})"))
            .collect();
        ports.push(format!(".{}(c{index}_out)", case.output.0));
        writeln!(
            verilog,
            "{}#({}) u{index} ({});",
            escaped(kind),
            params.join(", "),
            ports.join(", ")
        )
        .unwrap();

        let mut vectors: Vec<Vec<Value>> = Vec::with_capacity(VECTORS);
        for _ in 0..VECTORS {
            let vector = stimulus(kind, case, &mut rng, vectors.last());
            for ((port, _), value) in case.inputs.iter().zip(&vector) {
                write!(drive, "c{index}_{port} = {}; ", literal(value)).unwrap();
            }
            writeln!(drive, "#1 $display(\"%b\", c{index}_out);").unwrap();
            vectors.push(vector);
        }
        all_vectors.push(vectors);
    }
    verilog.push_str(&drive);
    verilog.push_str("$finish;\nend\nendmodule\n");

    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join("conform");
    std::fs::create_dir_all(&dir).unwrap();
    let stem = kind.name().trim_start_matches('$');
    let (source, compiled) = (
        dir.join(format!("{stem}.v")),
        dir.join(format!("{stem}.vvp")),
    );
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
    // A time limit, because a model that retriggers itself never finishes.
    let run = Command::new("timeout")
        .args(["120", "vvp", "-n"])
        .arg(&compiled)
        .output()
        .expect("vvp must be installed");
    assert!(
        run.status.success(),
        "vvp failed or timed out on {}:\n{}",
        compiled.display(),
        String::from_utf8_lossy(&run.stderr)
    );
    let stdout = String::from_utf8_lossy(&run.stdout);
    let mut expected = stdout
        .lines()
        .filter(|line| line.chars().all(|c| "01xz".contains(c)));

    // Replay the same vectors through the kernel.
    for (index, (case, vectors)) in cases.iter().zip(&all_vectors).enumerate() {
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
        let width_of = |port: &str| {
            case.inputs
                .iter()
                .chain([&case.output])
                .find(|(name, _)| *name == port)
                .map(|&(_, width)| width)
        };
        let describe = || {
            let params: Vec<String> = case
                .params
                .iter()
                .map(|(name, value)| match value {
                    P::Number(number) => format!("{name}={number}"),
                    P::Bits(value) => format!("{name}={value:?}"),
                })
                .collect();
            format!("{kind} case {index}: {}", params.join(" "))
        };
        let kernel = Kernel::new(kind, &params, &width_of)
            .unwrap_or_else(|error| panic!("{}\ncannot build kernel: {error}", describe()));
        // The kernel's own input order, as positions in `case.inputs`.
        let order: Vec<usize> = kernel
            .inputs()
            .iter()
            .map(|port| {
                case.inputs
                    .iter()
                    .position(|(name, _)| name == port)
                    .expect("known port")
            })
            .collect();
        assert_eq!(order.len(), case.inputs.len(), "{}", describe());

        let mut state = kernel.init();
        let unknown: Vec<Value> = case
            .inputs
            .iter()
            .map(|&(_, width)| Value::filled(width, Bit::X))
            .collect();
        let mut prev = &unknown;
        for (step, now) in vectors.iter().enumerate() {
            let pick = |values: &'_ Vec<Value>| -> Vec<Value> {
                order.iter().map(|&at| values[at].clone()).collect()
            };
            let (before, after) = (pick(prev), pick(now));
            let got = kernel.step(
                &before.iter().collect::<Vec<_>>(),
                &after.iter().collect::<Vec<_>>(),
                &mut state,
            );
            let want = expected.next().expect("one output line per vector");
            if got.to_string() != want {
                let show = |values: &Vec<Value>| {
                    case.inputs
                        .iter()
                        .zip(values)
                        .map(|((port, _), value)| format!("{port}={value:?}"))
                        .collect::<Vec<_>>()
                        .join(" ")
                };
                panic!(
                    "{}\nstep {step}\n  before: {}\n  inputs: {}\n  yosys:  {want}\n  kernel: {got}",
                    describe(),
                    show(prev),
                    show(now)
                );
            }
            prev = now;
        }
    }
    assert_eq!(expected.next(), None, "more output than vectors");
}

macro_rules! conformance {
    ($( $test:ident: $kind:ident, )*) => {
        $(
            #[test]
            #[ignore = "needs iverilog and yosys; run with `cargo xtask conform`"]
            fn $test() {
                conform(CellKind::$kind);
            }
        )*

        /// Every Yosys cell type in the supported set has a test above.
        #[test]
        fn every_cell_is_covered() {
            let covered = [$( CellKind::$kind ),*];
            for name in ALL {
                let kind = CellKind::from_yosys(name).unwrap_or_else(|| panic!("{name} is not supported"));
                assert!(covered.contains(&kind), "{name} has no conformance test");
            }
            assert_eq!(covered.len(), ALL.len());
        }
    };
}

/// The Yosys cell types CReda supports.
const ALL: [&str; 61] = [
    "$not",
    "$pos",
    "$neg",
    "$buf",
    "$and",
    "$or",
    "$xor",
    "$xnor",
    "$reduce_and",
    "$reduce_or",
    "$reduce_xor",
    "$reduce_xnor",
    "$reduce_bool",
    "$logic_not",
    "$logic_and",
    "$logic_or",
    "$shl",
    "$shr",
    "$sshl",
    "$sshr",
    "$shift",
    "$shiftx",
    "$lt",
    "$le",
    "$eq",
    "$ne",
    "$eqx",
    "$nex",
    "$ge",
    "$gt",
    "$add",
    "$sub",
    "$mul",
    "$div",
    "$mod",
    "$divfloor",
    "$modfloor",
    "$pow",
    "$slice",
    "$concat",
    "$mux",
    "$pmux",
    "$bmux",
    "$demux",
    "$tribuf",
    "$dff",
    "$dffe",
    "$adff",
    "$adffe",
    "$aldff",
    "$aldffe",
    "$sdff",
    "$sdffe",
    "$sdffce",
    "$dffsr",
    "$dffsre",
    "$sr",
    "$dlatch",
    "$adlatch",
    "$dlatchsr",
    "$mem_v2",
];

conformance! {
    not: Not, pos: Pos, neg: Neg, buf: Buf,
    and: And, or: Or, xor: Xor, xnor: Xnor,
    reduce_and: ReduceAnd, reduce_or: ReduceOr, reduce_xor: ReduceXor,
    reduce_xnor: ReduceXnor, reduce_bool: ReduceBool,
    logic_not: LogicNot, logic_and: LogicAnd, logic_or: LogicOr,
    shl: Shl, shr: Shr, sshl: Sshl, sshr: Sshr, shift: Shift, shiftx: Shiftx,
    lt: Lt, le: Le, eq: Eq, ne: Ne, eqx: Eqx, nex: Nex, ge: Ge, gt: Gt,
    add: Add, sub: Sub, mul: Mul, div: Div, modulo: Mod,
    divfloor: DivFloor, modfloor: ModFloor, pow: Pow,
    slice: Slice, concat: Concat, mux: Mux, pmux: Pmux, bmux: Bmux, demux: Demux,
    tribuf: Tribuf,
    dff: Dff, dffe: Dffe, adff: Adff, adffe: Adffe, aldff: Aldff, aldffe: Aldffe,
    sdff: Sdff, sdffe: Sdffe, sdffce: Sdffce, dffsr: Dffsr, dffsre: Dffsre,
    sr: Sr, dlatch: Dlatch, adlatch: Adlatch, dlatchsr: Dlatchsr,
    mem_v2: MemV2,
}
