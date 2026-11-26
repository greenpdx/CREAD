//! 4-state building blocks shared by the cell kernels.
//!
//! These follow Verilog expression semantics, because that is how Yosys
//! defines its cells: Z is read as X by every operator, and an unknown
//! operand makes an arithmetic result entirely unknown.

use creda_core::{Bit, Value};

use crate::big;

/// Resizes to `width`: truncates, or extends with the top bit when `signed`
/// and with zero otherwise. A signed X or Z top bit extends as itself.
pub fn extend(value: &Value, width: u32, signed: bool) -> Value {
    let fill = match value.width() {
        0 => Bit::Zero,
        _ if !signed => Bit::Zero,
        top => value.bit(top - 1),
    };
    Value::from_bits((0..width).map(|i| {
        if i < value.width() {
            value.bit(i)
        } else {
            fill
        }
    }))
}

pub fn all_x(width: u32) -> Value {
    Value::filled(width, Bit::X)
}

/// A one-bit result zero extended to `width`. Z becomes X.
pub fn flag(bit: Bit, width: u32) -> Value {
    let bit = if bit == Bit::Z { Bit::X } else { bit };
    Value::from_bits((0..width).map(|i| if i == 0 { bit } else { Bit::Zero }))
}

pub fn known(on: bool) -> Bit {
    if on { Bit::One } else { Bit::Zero }
}

/// Verilog truth value: 1 if any bit is 1, 0 if all are 0, else X.
pub fn truth(value: &Value) -> Bit {
    if value.bits().any(|bit| bit == Bit::One) {
        Bit::One
    } else if value.is_known() {
        Bit::Zero
    } else {
        Bit::X
    }
}

pub fn not_bit(bit: Bit) -> Bit {
    match bit {
        Bit::Zero => Bit::One,
        Bit::One => Bit::Zero,
        Bit::X | Bit::Z => Bit::X,
    }
}

/// A value fully known, as limbs. `None` if any bit is X or Z.
pub fn limbs(value: &Value) -> Option<Vec<u64>> {
    value.is_known().then(|| value.a_words().to_vec())
}

/// The low `width` bits of `limbs` as a known value.
pub fn from_limbs(limbs: &[u64], width: u32) -> Value {
    let count = creda_core::value::words(width);
    let mut a = limbs[..count.min(limbs.len())].to_vec();
    a.resize(count, 0);
    Value::from_planes(width, a, vec![0; count])
}

/// Bitwise NOT, AND, OR, XOR and XNOR on equal width values.
#[derive(Copy, Clone, PartialEq, Eq, Debug)]
pub enum Bitwise {
    And,
    Or,
    Xor,
    Xnor,
}

pub fn not(value: &Value) -> Value {
    let a = value
        .a_words()
        .iter()
        .zip(value.b_words())
        .map(|(&a, &b)| !a | b)
        .collect();
    Value::from_planes(value.width(), a, value.b_words().to_vec())
}

pub fn bitwise(op: Bitwise, x: &Value, y: &Value) -> Value {
    debug_assert_eq!(x.width(), y.width());
    let mut a = Vec::with_capacity(x.a_words().len());
    let mut b = Vec::with_capacity(x.a_words().len());
    let words = x
        .a_words()
        .iter()
        .zip(x.b_words())
        .zip(y.a_words().iter().zip(y.b_words()));
    for ((&xa, &xb), (&ya, &yb)) in words {
        let (x1, x0) = (xa & !xb, !xa & !xb);
        let (y1, y0) = (ya & !yb, !ya & !yb);
        // Bits known to be 1 and bits known to be 0; the rest are X.
        let (one, zero) = match op {
            Bitwise::And => (x1 & y1, x0 | y0),
            Bitwise::Or => (x1 | y1, x0 & y0),
            Bitwise::Xor => ((x1 & y0) | (x0 & y1), (x1 & y1) | (x0 & y0)),
            Bitwise::Xnor => ((x1 & y1) | (x0 & y0), (x1 & y0) | (x0 & y1)),
        };
        let unknown = !(one | zero);
        a.push(one | unknown);
        b.push(unknown);
    }
    Value::from_planes(x.width(), a, b)
}

/// What `cond ? x : y` gives when `cond` is unknown: a bit both sides agree
/// on, and X everywhere else.
///
/// Two Z bits give Z. IEEE 1364 says X there, but Icarus Verilog and
/// Yosys's own evaluator both keep the Z, and those are the references.
pub fn merge(x: &Value, y: &Value) -> Value {
    debug_assert_eq!(x.width(), y.width());
    Value::from_bits(
        x.bits()
            .zip(y.bits())
            .map(|(x, y)| if x == y { x } else { Bit::X }),
    )
}

/// Verilog `==` on equal width values: 0 if some bit is known on both sides
/// and differs, else X if any bit is unknown, else 1.
pub fn equal(x: &Value, y: &Value) -> Bit {
    debug_assert_eq!(x.width(), y.width());
    let differs = x
        .bits()
        .zip(y.bits())
        .any(|(x, y)| x.is_known() && y.is_known() && x != y);
    if differs {
        Bit::Zero
    } else if x.is_known() && y.is_known() {
        Bit::One
    } else {
        Bit::X
    }
}

/// A shift amount or index, if fully known. Values too large for `u32`
/// saturate, which is always beyond any signal width.
pub fn amount(value: &Value) -> Option<u32> {
    let limbs = limbs(value)?;
    let small = limbs.first().copied().unwrap_or(0);
    let fits = big::is_zero(limbs.get(1..).unwrap_or(&[])) && small < u64::from(u32::MAX);
    Some(if fits { small as u32 } else { u32::MAX })
}

/// Wire resolution of two drivers: Z yields to the other driver, equal
/// known bits stand, anything else is X.
pub fn resolve_bit(x: Bit, y: Bit) -> Bit {
    match (x, y) {
        (Bit::Z, other) | (other, Bit::Z) => other,
        (x, y) if x == y && x.is_known() => x,
        _ => Bit::X,
    }
}
