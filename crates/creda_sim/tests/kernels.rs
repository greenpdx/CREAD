//! Kernel behavior that the Icarus conformance run cannot check: cells that
//! are CReda's own, and the places where Icarus Verilog itself is wrong or
//! the Yosys model cannot be simulated.

use std::collections::BTreeMap;

use creda_core::cell::CellKind;
use creda_core::ir::Param;
use creda_core::{Bit, Value};
use creda_sim::{Kernel, State};
use proptest::prelude::*;

fn kernel(kind: CellKind, params: &[(&str, Value)], ports: &[(&str, u32)]) -> Kernel {
    let params: BTreeMap<String, Param> = params
        .iter()
        .map(|(name, value)| ((*name).to_owned(), Param::Bits(value.clone())))
        .collect();
    let width_of = |port: &str| {
        ports
            .iter()
            .find(|(name, _)| *name == port)
            .map(|&(_, width)| width)
    };
    Kernel::new(kind, &params, &width_of).unwrap()
}

fn num(number: u32) -> Value {
    Value::from_u64(32, number.into())
}

fn v(text: &str) -> Value {
    Value::from_binary_str(text).unwrap()
}

fn eval(kernel: &Kernel, inputs: &[Value]) -> Value {
    let inputs: Vec<&Value> = inputs.iter().collect();
    kernel.step(&inputs, &inputs, &mut State::None)
}

/// A two input operator on `width` bit operands and result.
fn operator(kind: CellKind, signed: bool, width: u32) -> Kernel {
    let params = [
        ("A_SIGNED", num(signed.into())),
        ("B_SIGNED", num(signed.into())),
        ("A_WIDTH", num(width)),
        ("B_WIDTH", num(width)),
        ("Y_WIDTH", num(width)),
    ];
    kernel(kind, &params, &[("A", width), ("B", width), ("Y", width)])
}

fn wide(number: u128, width: u32) -> Value {
    Value::from_bits((0..width).map(|bit| {
        if number >> bit & 1 == 1 {
            Bit::One
        } else {
            Bit::Zero
        }
    }))
}

fn to_u128(value: &Value) -> u128 {
    value.bits().enumerate().fold(0, |sum, (bit, value)| {
        sum | u128::from(value == Bit::One) << bit
    })
}

/// The low `width` bits of a signed number.
fn low(number: i128, width: u32) -> u128 {
    if width == 128 {
        number as u128
    } else {
        number as u128 & ((1 << width) - 1)
    }
}

/// Sign extends the low `width` bits.
fn signed(number: u128, width: u32) -> i128 {
    (number << (128 - width)) as i128 >> (128 - width)
}

proptest! {
    // Icarus Verilog returns 0 for unsigned division wider than 64 bits
    // when the dividend's top bit is set, so wide division is checked
    // against native arithmetic instead.
    #[test]
    fn wide_unsigned_division(a in any::<u128>(), b in any::<u128>(), width in 65u32..=128) {
        let (a, b) = (low(a as i128, width), low(b as i128, width));
        let run = |kind| to_u128(&eval(&operator(kind, false, width), &[wide(a, width), wide(b, width)]));
        match (a.checked_div(b), a.checked_rem(b)) {
            (Some(quotient), Some(remainder)) => {
                prop_assert_eq!(run(CellKind::Div), quotient);
                prop_assert_eq!(run(CellKind::Mod), remainder);
                prop_assert_eq!(run(CellKind::DivFloor), quotient);
                prop_assert_eq!(run(CellKind::ModFloor), remainder);
            }
            _ => {
                let inputs = [wide(a, width), wide(b, width)];
                let quotient = eval(&operator(CellKind::Div, false, width), &inputs);
                prop_assert!(quotient.bits().all(|bit| bit == Bit::X));
            }
        }
    }

    #[test]
    fn wide_signed_division(a in any::<u128>(), b in any::<u128>(), width in 65u32..=127) {
        let (a, b) = (signed(a, width), signed(b, width));
        prop_assume!(b != 0);
        let run = |kind| {
            let inputs = [wide(low(a, width), width), wide(low(b, width), width)];
            to_u128(&eval(&operator(kind, true, width), &inputs))
        };
        prop_assert_eq!(run(CellKind::Div), low(a / b, width));
        prop_assert_eq!(run(CellKind::Mod), low(a % b, width));
        prop_assert_eq!(run(CellKind::DivFloor), low(a.div_euclid(b) - i128::from(a.rem_euclid(b) != 0 && b < 0), width));
        let floor_mod = a.rem_euclid(b) + if a.rem_euclid(b) != 0 && b < 0 { b } else { 0 };
        prop_assert_eq!(run(CellKind::ModFloor), low(floor_mod, width));
    }

    #[test]
    fn wide_arithmetic(a in any::<u128>(), b in any::<u128>(), width in 65u32..=128) {
        let (a, b) = (low(a as i128, width), low(b as i128, width));
        let run = |kind| to_u128(&eval(&operator(kind, false, width), &[wide(a, width), wide(b, width)]));
        prop_assert_eq!(run(CellKind::Add), low(a.wrapping_add(b) as i128, width));
        prop_assert_eq!(run(CellKind::Sub), low(a.wrapping_sub(b) as i128, width));
        prop_assert_eq!(run(CellKind::Mul), low(a.wrapping_mul(b) as i128, width));
    }
}

#[test]
fn signed_division_rounds_as_named() {
    let run = |kind, a: i128, b: i128| {
        let inputs = [wide(low(a, 8), 8), wide(low(b, 8), 8)];
        signed(to_u128(&eval(&operator(kind, true, 8), &inputs)), 8)
    };
    // Truncating division rounds toward zero; flooring rounds down.
    assert_eq!(
        (run(CellKind::Div, -7, 2), run(CellKind::Mod, -7, 2)),
        (-3, -1)
    );
    assert_eq!(
        (
            run(CellKind::DivFloor, -7, 2),
            run(CellKind::ModFloor, -7, 2)
        ),
        (-4, 1)
    );
    assert_eq!(
        (run(CellKind::Div, 7, -2), run(CellKind::Mod, 7, -2)),
        (-3, 1)
    );
    assert_eq!(
        (
            run(CellKind::DivFloor, 7, -2),
            run(CellKind::ModFloor, 7, -2)
        ),
        (-4, -1)
    );
    assert_eq!(
        (
            run(CellKind::DivFloor, -8, 2),
            run(CellKind::ModFloor, -8, 2)
        ),
        (-4, 0)
    );
    // The one overflow: the most negative number divided by -1 wraps.
    assert_eq!(run(CellKind::Div, -128, -1), -128);
}

/// Negative exponents follow the table in IEEE 1364. Icarus Verilog does
/// not follow it consistently, so the conformance run leaves them out.
#[test]
fn negative_exponents_follow_ieee_1364() {
    let power = |a_signed: bool, a: i128, b: i128| {
        let params = [
            ("A_SIGNED", num(a_signed.into())),
            ("B_SIGNED", num(1)),
            ("A_WIDTH", num(8)),
            ("B_WIDTH", num(4)),
            ("Y_WIDTH", num(8)),
        ];
        let cell = kernel(CellKind::Pow, &params, &[("A", 8), ("B", 4), ("Y", 8)]);
        eval(&cell, &[wide(low(a, 8), 8), wide(low(b, 4), 4)])
    };
    let number = |value: Value| signed(to_u128(&value), 8);
    // 1 to any power is 1.
    assert_eq!(number(power(true, 1, -1)), 1);
    assert_eq!(number(power(false, 1, -3)), 1);
    // -1 alternates.
    assert_eq!(number(power(true, -1, -1)), -1);
    assert_eq!(number(power(true, -1, -2)), 1);
    // Anything larger in magnitude rounds to 0.
    assert_eq!(number(power(true, 2, -3)), 0);
    assert_eq!(number(power(true, -5, -1)), 0);
    assert_eq!(number(power(false, 255, -1)), 0);
    // 0 to a negative power is a division by zero.
    assert!(power(true, 0, -1).bits().all(|bit| bit == Bit::X));
    // And the ordinary cases still hold.
    assert_eq!(number(power(true, -3, 2)), 9);
    assert_eq!(number(power(true, -3, 3)), -27);
    assert_eq!(number(power(true, 7, 0)), 1);
}

#[test]
fn join_puts_the_first_input_lowest() {
    let join = kernel(
        CellKind::Join,
        &[],
        &[("0", 2), ("1", 3), ("2", 1), ("Y", 6)],
    );
    assert_eq!(join.inputs(), ["0", "1", "2"]);
    assert_eq!(eval(&join, &[v("01"), v("x1z"), v("1")]), v("1x1z01"));
}

#[test]
fn resolve_follows_wire_rules() {
    let resolve = kernel(CellKind::Resolve, &[], &[("0", 6), ("1", 6), ("Y", 6)]);
    // Per bit: Z yields, agreement stands, conflict and X give X.
    assert_eq!(eval(&resolve, &[v("zz0110"), v("z1z10x")]), v("z101xx"));

    let three = kernel(
        CellKind::Resolve,
        &[],
        &[("0", 2), ("1", 2), ("2", 2), ("Y", 2)],
    );
    assert_eq!(eval(&three, &[v("zz"), v("z1"), v("0z")]), v("01"));
    assert_eq!(eval(&three, &[v("1z"), v("z1"), v("0z")]), v("x1"));
}

fn memory_params(rd_clocked: bool) -> Vec<(&'static str, Value)> {
    vec![
        ("SIZE", num(4)),
        ("OFFSET", num(0)),
        ("ABITS", num(2)),
        ("WIDTH", num(4)),
        ("INIT", v("1111101001010000")),
        ("RD_PORTS", num(1)),
        ("RD_CLK_ENABLE", v(if rd_clocked { "1" } else { "0" })),
        ("RD_CLK_POLARITY", v("1")),
        ("RD_TRANSPARENCY_MASK", v("0")),
        ("RD_COLLISION_X_MASK", v("0")),
        ("RD_CE_OVER_SRST", v("0")),
        ("RD_ARST_VALUE", v("0000")),
        ("RD_SRST_VALUE", v("0000")),
        ("RD_INIT_VALUE", v("0011")),
        ("WR_PORTS", num(1)),
        ("WR_CLK_ENABLE", v("1")),
        ("WR_CLK_POLARITY", v("1")),
    ]
}

const MEMORY_PORTS: [(&str, u32); 10] = [
    ("RD_CLK", 1),
    ("RD_EN", 1),
    ("RD_ARST", 1),
    ("RD_SRST", 1),
    ("RD_ADDR", 2),
    ("RD_DATA", 4),
    ("WR_CLK", 1),
    ("WR_EN", 4),
    ("WR_ADDR", 2),
    ("WR_DATA", 4),
];

/// Inputs in kernel order: RD_CLK RD_EN RD_ARST RD_SRST RD_ADDR WR_CLK
/// WR_EN WR_ADDR WR_DATA.
fn memory_inputs(
    rd_clk: &str,
    rd_addr: &str,
    wr_clk: &str,
    wr_en: &str,
    wr_addr: &str,
    wr_data: &str,
) -> Vec<Value> {
    vec![
        v(rd_clk),
        v("1"),
        v("0"),
        v("0"),
        v(rd_addr),
        v(wr_clk),
        v(wr_en),
        v(wr_addr),
        v(wr_data),
    ]
}

fn step(kernel: &Kernel, state: &mut State, prev: &[Value], now: &[Value]) -> Value {
    kernel.step(
        &prev.iter().collect::<Vec<_>>(),
        &now.iter().collect::<Vec<_>>(),
        state,
    )
}

#[test]
fn memory_reads_and_writes() {
    let memory = kernel(CellKind::MemV2, &memory_params(false), &MEMORY_PORTS);
    let mut state = memory.init();

    // An unclocked read port shows the initial contents at once.
    let a = memory_inputs("0", "10", "0", "0000", "00", "0000");
    assert_eq!(step(&memory, &mut state, &a, &a), v("1010"));

    // A write needs a clock edge, and only enabled bits change.
    let b = memory_inputs("0", "10", "0", "0011", "10", "0101");
    assert_eq!(step(&memory, &mut state, &a, &b), v("1010"));
    let c = memory_inputs("0", "10", "1", "0011", "10", "0101");
    assert_eq!(step(&memory, &mut state, &b, &c), v("1001"));

    // An unknown or out of range address reads as X.
    let d = memory_inputs("0", "1x", "1", "0011", "10", "0101");
    assert_eq!(step(&memory, &mut state, &c, &d), v("xxxx"));
}

#[test]
fn a_clocked_read_port_holds_its_value() {
    let memory = kernel(CellKind::MemV2, &memory_params(true), &MEMORY_PORTS);
    let mut state = memory.init();

    // Before any clock edge the port shows RD_INIT_VALUE.
    let a = memory_inputs("0", "01", "0", "0000", "00", "0000");
    assert_eq!(step(&memory, &mut state, &a, &a), v("0011"));
    // The address alone changes nothing.
    let b = memory_inputs("0", "11", "0", "0000", "00", "0000");
    assert_eq!(step(&memory, &mut state, &a, &b), v("0011"));
    // The edge reads.
    let c = memory_inputs("1", "11", "0", "0000", "00", "0000");
    assert_eq!(step(&memory, &mut state, &b, &c), v("1111"));
}

/// The Yosys model treats a Z clock as matching any edge and then
/// retriggers itself forever. CReda treats a floating clock as no edge.
#[test]
fn a_floating_memory_clock_is_not_an_edge() {
    let memory = kernel(CellKind::MemV2, &memory_params(true), &MEMORY_PORTS);
    let mut state = memory.init();
    let a = memory_inputs("0", "11", "0", "1111", "00", "0110");
    step(&memory, &mut state, &a, &a);
    let b = memory_inputs("z", "11", "z", "1111", "00", "0110");
    assert_eq!(step(&memory, &mut state, &a, &b), v("0011"));
    let State::Memory(contents) = &state else {
        panic!("memory state")
    };
    assert_eq!(contents.words[0], v("0000"));
}

#[test]
fn mismatched_cells_are_refused() {
    let build = |kind, params: &[(&str, Value)], ports: &[(&str, u32)]| {
        let params: BTreeMap<String, Param> = params
            .iter()
            .map(|(name, value)| ((*name).to_owned(), Param::Bits(value.clone())))
            .collect();
        let width_of = |port: &str| {
            ports
                .iter()
                .find(|(name, _)| *name == port)
                .map(|&(_, width)| width)
        };
        Kernel::new(kind, &params, &width_of)
            .unwrap_err()
            .to_string()
    };
    let not = [
        ("A_SIGNED", num(0)),
        ("A_WIDTH", num(4)),
        ("Y_WIDTH", num(4)),
    ];

    let error = build(CellKind::Not, &not, &[("A", 3), ("Y", 4)]);
    assert!(
        error.contains("port A has 3 bits connected, expected 4"),
        "{error}"
    );
    let error = build(CellKind::Not, &not, &[("A", 4)]);
    assert!(error.contains("port Y is not connected"), "{error}");
    let error = build(CellKind::Not, &not[..2], &[("A", 4), ("Y", 4)]);
    assert!(error.contains("parameter Y_WIDTH is missing"), "{error}");
    let error = build(CellKind::Join, &[], &[("Y", 4)]);
    assert!(error.contains("no inputs"), "{error}");
}
