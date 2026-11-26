//! Combinational cell kernels.
//!
//! Each follows the cell's model in Yosys `simlib.v`, which is written in
//! Verilog expressions, so widths and signedness follow Verilog's rules:
//! operands are extended to the widest of the operands and the result
//! before the operation, and extension is signed only when every operand
//! is signed.

use std::cmp::Ordering;

use creda_core::{Bit, Value};

use crate::big;
use crate::logic::{
    self, Bitwise, all_x, amount, equal, extend, flag, from_limbs, known, limbs, merge, not_bit,
    truth,
};

#[derive(Copy, Clone, PartialEq, Eq, Debug)]
pub enum Unary {
    Not,
    Pos,
    Neg,
    ReduceAnd,
    ReduceOr,
    ReduceXor,
    ReduceXnor,
    ReduceBool,
    LogicNot,
}

#[derive(Copy, Clone, PartialEq, Eq, Debug)]
pub enum Binary {
    And,
    Or,
    Xor,
    Xnor,
    Add,
    Sub,
    Mul,
    Div,
    Mod,
    DivFloor,
    ModFloor,
    Pow,
    Lt,
    Le,
    Ge,
    Gt,
    Eq,
    Ne,
    Eqx,
    Nex,
    LogicAnd,
    LogicOr,
    Shl,
    Shr,
    Sshl,
    Sshr,
    Shift,
    Shiftx,
}

/// A combinational cell with its parameters decoded. The comment on each
/// variant gives the order of its inputs.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum CombOp {
    /// `A`
    Unary { op: Unary, signed: bool, y: u32 },
    /// `A B`
    Binary {
        op: Binary,
        a_signed: bool,
        b_signed: bool,
        y: u32,
    },
    /// `A`
    Buf,
    /// `A`
    Slice { offset: u32, y: u32 },
    /// `A B`; `A` is the low part.
    Concat,
    /// `A B S`; `S` selects `B`.
    Mux,
    /// `A B S`; bit `i` of `S` selects word `i` of `B`, none selects `A`.
    Pmux { width: u32 },
    /// `A S`; `S` is the index of the word of `A` to pass.
    Bmux { width: u32 },
    /// `A S`; `A` goes to word `S` of the output, the rest is zero.
    Demux { width: u32 },
    /// `A EN`
    Tribuf,
    /// Any number of inputs, the first least significant.
    Join,
    /// Any number of drivers of the same wires.
    Resolve,
}

impl CombOp {
    pub fn eval(&self, inputs: &[&Value]) -> Value {
        match *self {
            CombOp::Unary { op, signed, y } => unary(op, signed, y, inputs[0]),
            CombOp::Binary {
                op,
                a_signed,
                b_signed,
                y,
            } => binary(op, a_signed, b_signed, y, inputs[0], inputs[1]),
            CombOp::Buf => inputs[0].clone(),
            CombOp::Slice { offset, y } => {
                let a = inputs[0];
                Value::from_bits((0..y).map(|i| match offset.checked_add(i) {
                    Some(at) if at < a.width() => a.bit(at),
                    _ => Bit::Zero,
                }))
            }
            CombOp::Concat | CombOp::Join => Value::concat(inputs.iter().copied()),
            CombOp::Mux => match inputs[2].bit(0) {
                Bit::Zero => inputs[0].clone(),
                Bit::One => inputs[1].clone(),
                Bit::X | Bit::Z => merge(inputs[0], inputs[1]),
            },
            CombOp::Pmux { width } => pmux(width, inputs[0], inputs[1], inputs[2]),
            CombOp::Bmux { width } => bmux(width, inputs[0], inputs[1], inputs[1].width()),
            CombOp::Demux { width } => demux(width, inputs[0], inputs[1]),
            CombOp::Tribuf => match inputs[1].bit(0) {
                Bit::One => inputs[0].clone(),
                Bit::Zero => Value::filled(inputs[0].width(), Bit::Z),
                Bit::X | Bit::Z => merge(inputs[0], &Value::filled(inputs[0].width(), Bit::Z)),
            },
            CombOp::Resolve => {
                let width = inputs[0].width();
                Value::from_bits((0..width).map(|i| {
                    inputs
                        .iter()
                        .map(|driver| driver.bit(i))
                        .fold(Bit::Z, logic::resolve_bit)
                }))
            }
        }
    }
}

fn unary(op: Unary, signed: bool, y: u32, a: &Value) -> Value {
    let parity = || match limbs(a) {
        Some(limbs) => known(limbs.iter().map(|limb| limb.count_ones()).sum::<u32>() % 2 == 1),
        None => Bit::X,
    };
    match op {
        Unary::Not => logic::not(&extend(a, y, signed)),
        Unary::Pos => extend(a, y, signed),
        Unary::Neg => {
            let width = a.width().max(y);
            match limbs(&extend(a, width, signed)) {
                Some(limbs) => from_limbs(&big::negate(&limbs), y),
                None => all_x(y),
            }
        }
        Unary::ReduceAnd => {
            let bit = if a.bits().any(|bit| bit == Bit::Zero) {
                Bit::Zero
            } else {
                if a.is_known() { Bit::One } else { Bit::X }
            };
            flag(bit, y)
        }
        Unary::ReduceOr | Unary::ReduceBool => flag(truth(a), y),
        Unary::ReduceXor => flag(parity(), y),
        Unary::ReduceXnor => flag(not_bit(parity()), y),
        Unary::LogicNot => flag(not_bit(truth(a)), y),
    }
}

fn binary(op: Binary, a_signed: bool, b_signed: bool, y: u32, a: &Value, b: &Value) -> Value {
    let both = a_signed && b_signed;
    let widest = a.width().max(b.width());
    let bitwise = |op| logic::bitwise(op, &extend(a, y, both), &extend(b, y, both));
    // Shifts extend only the value being shifted; the amount is unsigned.
    let shifted = || extend(a, a.width().max(y), a_signed);
    match op {
        Binary::And => bitwise(Bitwise::And),
        Binary::Or => bitwise(Bitwise::Or),
        Binary::Xor => bitwise(Bitwise::Xor),
        Binary::Xnor => bitwise(Bitwise::Xnor),

        Binary::Add
        | Binary::Sub
        | Binary::Mul
        | Binary::Div
        | Binary::Mod
        | Binary::DivFloor
        | Binary::ModFloor => arithmetic(op, both, y, a, b),
        Binary::Pow => power(a_signed, b_signed, y, a, b),

        Binary::Lt | Binary::Le | Binary::Ge | Binary::Gt => {
            let sides = (
                limbs(&extend(a, widest, both)),
                limbs(&extend(b, widest, both)),
            );
            let (Some(x), Some(z)) = sides else {
                return flag(Bit::X, y);
            };
            let order = if both && widest > 0 {
                match (big::bit(&x, widest - 1), big::bit(&z, widest - 1)) {
                    (true, false) => Ordering::Less,
                    (false, true) => Ordering::Greater,
                    _ => big::compare(&x, &z),
                }
            } else {
                big::compare(&x, &z)
            };
            let holds = match op {
                Binary::Lt => order == Ordering::Less,
                Binary::Le => order != Ordering::Greater,
                Binary::Ge => order != Ordering::Less,
                _ => order == Ordering::Greater,
            };
            flag(known(holds), y)
        }
        Binary::Eq | Binary::Ne => {
            let same = equal(&extend(a, widest, both), &extend(b, widest, both));
            flag(
                if op == Binary::Eq {
                    same
                } else {
                    not_bit(same)
                },
                y,
            )
        }
        Binary::Eqx | Binary::Nex => {
            let same = extend(a, widest, both) == extend(b, widest, both);
            flag(known(same == (op == Binary::Eqx)), y)
        }
        Binary::LogicAnd => flag(
            match (truth(a), truth(b)) {
                (Bit::Zero, _) | (_, Bit::Zero) => Bit::Zero,
                (Bit::One, Bit::One) => Bit::One,
                _ => Bit::X,
            },
            y,
        ),
        Binary::LogicOr => flag(
            match (truth(a), truth(b)) {
                (Bit::One, _) | (_, Bit::One) => Bit::One,
                (Bit::Zero, Bit::Zero) => Bit::Zero,
                _ => Bit::X,
            },
            y,
        ),

        Binary::Shl | Binary::Sshl => shift_left(&shifted(), amount(b), y),
        Binary::Shr => shift_right(&shifted(), amount(b), Bit::Zero, y),
        Binary::Sshr => {
            let value = shifted();
            let fill = match value.width() {
                width if a_signed && width > 0 => value.bit(width - 1),
                _ => Bit::Zero,
            };
            shift_right(&value, amount(b), fill, y)
        }
        Binary::Shift => {
            // A signed amount shifts left when negative. The right shift is
            // logical even when the value is signed.
            if b_signed && b.width() > 0 && b.bit(b.width() - 1) == Bit::One && b.is_known() {
                let left = from_limbs(&big::negate(b.a_words()), b.width());
                shift_left(&shifted(), amount(&left), y)
            } else {
                shift_right(&shifted(), amount(b), Bit::Zero, y)
            }
        }
        Binary::Shiftx => {
            // An indexed part select; bits outside the value read as X.
            if !b.is_known() {
                return all_x(y);
            }
            let negative = b_signed && b.width() > 0 && b.bit(b.width() - 1) == Bit::One;
            let index = if negative {
                let magnitude = from_limbs(&big::negate(b.a_words()), b.width());
                -i64::from(amount(&magnitude).expect("known"))
            } else {
                i64::from(amount(b).expect("known"))
            };
            Value::from_bits((0..y).map(|k| match index + i64::from(k) {
                at if (0..i64::from(a.width())).contains(&at) => a.bit(at as u32),
                _ => Bit::X,
            }))
        }
    }
}

fn shift_left(value: &Value, by: Option<u32>, y: u32) -> Value {
    let Some(by) = by else { return all_x(y) };
    Value::from_bits((0..y).map(|i| match i.checked_sub(by) {
        Some(from) if from < value.width() => value.bit(from),
        _ => Bit::Zero,
    }))
}

fn shift_right(value: &Value, by: Option<u32>, fill: Bit, y: u32) -> Value {
    let Some(by) = by else { return all_x(y) };
    Value::from_bits((0..y).map(|i| match i.checked_add(by) {
        Some(from) if from < value.width() => value.bit(from),
        _ => fill,
    }))
}

/// Keeps the low `width` bits.
fn trim(limbs: Vec<u64>, width: u32) -> Vec<u64> {
    from_limbs(&limbs, width).a_words().to_vec()
}

fn arithmetic(op: Binary, signed: bool, y: u32, a: &Value, b: &Value) -> Value {
    let width = a.width().max(b.width()).max(y);
    let sides = (
        limbs(&extend(a, width, signed)),
        limbs(&extend(b, width, signed)),
    );
    let (Some(x), Some(z)) = sides else {
        return all_x(y);
    };
    let result = match op {
        Binary::Add => big::add(&x, &z),
        Binary::Sub => big::subtract(&x, &z),
        Binary::Mul => big::multiply(&x, &z),
        _ if big::is_zero(&z) => return all_x(y),
        _ => {
            // Divide magnitudes, then give the results their signs.
            let x_negative = signed && big::bit(&x, width - 1);
            let z_negative = signed && big::bit(&z, width - 1);
            let magnitude = |limbs: &[u64], negative: bool| match negative {
                true => trim(big::negate(limbs), width),
                false => limbs.to_vec(),
            };
            let (quotient, remainder) =
                big::divide(&magnitude(&x, x_negative), &magnitude(&z, z_negative));
            let signed_as = |limbs: &[u64], negative: bool| match negative {
                true => big::negate(limbs),
                false => limbs.to_vec(),
            };
            let truncated = signed_as(&quotient, x_negative != z_negative);
            let rest = signed_as(&remainder, x_negative);
            // Flooring differs from truncation only when the signs differ
            // and the division is inexact.
            let floors = x_negative != z_negative && !big::is_zero(&remainder);
            match op {
                Binary::Div => truncated,
                Binary::Mod => rest,
                Binary::DivFloor if floors => {
                    let mut one = vec![0u64; truncated.len()];
                    one[0] = 1;
                    big::subtract(&truncated, &one)
                }
                Binary::DivFloor => truncated,
                Binary::ModFloor if floors => big::add(&rest, &z),
                _ => rest,
            }
        }
    };
    from_limbs(&result, y)
}

fn power(a_signed: bool, b_signed: bool, y: u32, a: &Value, b: &Value) -> Value {
    let width = a.width().max(y);
    let (Some(base), Some(exponent)) = (limbs(&extend(a, width, a_signed)), limbs(b)) else {
        return all_x(y);
    };
    if width == 0 {
        return Value::zeros(0);
    }
    let mut one = vec![0u64; base.len()];
    one[0] = 1;

    if b_signed && b.width() > 0 && big::bit(&exponent, b.width() - 1) {
        // A negative exponent: only 0, 1 and -1 have a defined power.
        let minus_one = trim(vec![u64::MAX; base.len()], width);
        return if big::is_zero(&base) {
            all_x(y)
        } else if base == one {
            from_limbs(&one, y)
        } else if a_signed && base == minus_one {
            let odd = big::bit(&exponent, 0);
            from_limbs(if odd { &minus_one } else { &one }, y)
        } else {
            Value::zeros(y)
        };
    }

    let mut result = one;
    let mut square = base;
    for index in 0..b.width() {
        if big::bit(&exponent, index) {
            result = big::multiply(&result, &square);
        }
        square = big::multiply(&square, &square);
    }
    from_limbs(&result, y)
}

fn pmux(width: u32, a: &Value, b: &Value, s: &Value) -> Value {
    let mut chosen = None;
    for (index, select) in s.bits().enumerate() {
        match select {
            // The model's `case` has no branch for Z, so Z selects nothing.
            Bit::Zero | Bit::Z => {}
            Bit::One if chosen.is_none() => chosen = Some(index as u32),
            Bit::One | Bit::X => return all_x(width),
        }
    }
    match chosen {
        Some(index) => b.slice(index * width, width),
        None => a.clone(),
    }
}

fn bmux(width: u32, a: &Value, s: &Value, select_bits: u32) -> Value {
    if select_bits == 0 {
        return a.slice(0, width);
    }
    let half = width << (select_bits - 1);
    let low = bmux(width, &a.slice(0, half), s, select_bits - 1);
    let high = bmux(width, &a.slice(half, half), s, select_bits - 1);
    match s.bit(select_bits - 1) {
        Bit::Zero => low,
        Bit::One => high,
        Bit::X | Bit::Z => merge(&low, &high),
    }
}

fn demux(width: u32, a: &Value, s: &Value) -> Value {
    let zero = Value::zeros(width);
    let words: Vec<Value> = (0..1u64 << s.width())
        .map(|index| match equal(s, &Value::from_u64(s.width(), index)) {
            Bit::One => a.clone(),
            Bit::Zero => zero.clone(),
            Bit::X | Bit::Z => merge(a, &zero),
        })
        .collect();
    Value::concat(&words)
}
