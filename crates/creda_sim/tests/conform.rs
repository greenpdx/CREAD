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
use std::path::Path;
use std::process::Command;

use creda_core::cell::{CellKind, Class};
use creda_core::ir::Param;
use creda_core::{Bit, Value};
use creda_sim::Kernel;

mod common;
use common::{Case, P, Rng, shape, simlib};

/// Parameter sets per cell type, and input vectors per parameter set.
const CASES: usize = 100;
const VECTORS: usize = 400;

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
