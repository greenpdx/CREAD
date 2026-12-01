//! An expression's value, by Verilog's rules: an operand of `+`, `&` and
//! the like is taken to the width of all around it, signed only if all
//! of them are; a comparison's operands to the wider of the two; a
//! select, a concatenation and a comparison are their own width.
//!
//! What an expression reads (a variable, the design, the time, a
//! function) is given by [`Leaves`]: the program running, or nothing when
//! a constant is worked out.

use creda_core::Bit;
use creda_core::value::Value;

use super::program::{Node, X};
use creda_core::ops as bits;

pub trait Leaves {
    /// A value read: a variable, a word of an array, a wire of the
    /// design, the time, `$random`, a function called.
    fn leaf(&mut self, node: &Node) -> Result<Value, String>;
}

/// `node` at `width` bits, extended as signed if `signed` (the context
/// is, and so is every operand in it).
pub fn eval(
    node: &Node,
    width: u32,
    signed: bool,
    leaves: &mut dyn Leaves,
) -> Result<Value, String> {
    let fit = |value: Value| bits::resize(&value, width, signed);
    // What is its own width: worked out at that width, then fitted.
    let own =
        |leaves: &mut dyn Leaves, inner: &Node| eval(inner, inner.width, inner.signed, leaves);
    Ok(match &node.x {
        X::Const(value) => fit(value.clone()),
        X::Var(_)
        | X::Elem(..)
        | X::Dut(_)
        | X::DutWord(..)
        | X::Time
        | X::Random(_)
        | X::Urandom(_)
        | X::Call(..)
        | X::Plusargs(..) => {
            let value = leaves.leaf(node)?;
            fit(bits::resize(&value, node.width, node.signed))
        }
        X::Signed(inner) | X::Unsigned(inner) => {
            let value = own(leaves, inner)?;
            fit(value)
        }
        X::Bit(base, index, msb, lsb) => {
            let base = own(leaves, base)?;
            let at = own(leaves, index)?;
            let value = match bits::index(&at, index.signed) {
                Some(at) => bits::bits_from(&base, place(at, *msb, *lsb), 1),
                None => bits::all_x(1),
            };
            fit_unsigned(value, width)
        }
        X::Part(base, op, first, second, msb, lsb) => {
            let base_value = own(leaves, base)?;
            let a = own(leaves, first)?;
            let b = own(leaves, second)?;
            let value = match (
                bits::index(&a, first.signed),
                bits::index(&b, second.signed),
            ) {
                (Some(a), Some(b)) => {
                    let (top, bottom) = match op.as_str() {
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
                    let (high, low) = (place(top, *msb, *lsb), place(bottom, *msb, *lsb));
                    bits::bits_from(&base_value, high.min(low), node.width)
                }
                _ => bits::all_x(node.width),
            };
            fit_unsigned(value, width)
        }
        X::Unary(op, inner) => match op.as_str() {
            "+" => eval(inner, width, signed, leaves)?,
            "-" => bits::neg(&eval(inner, width, signed, leaves)?),
            "~" => bits::not(&eval(inner, width, signed, leaves)?),
            "!" => {
                let value = own(leaves, inner)?;
                fit_unsigned(bits::bool_value(bits::truth(&value).map(|on| !on)), width)
            }
            reduction => {
                let value = own(leaves, inner)?;
                fit_unsigned(bits::reduce(reduction, &value), width)
            }
        },
        X::Binary(left, op, right) => binary(left, op, right, width, signed, leaves)?,
        X::Ternary(cond, yes, no) => {
            let cond = own(leaves, cond)?;
            match bits::truth(&cond) {
                Some(true) => eval(yes, width, signed, leaves)?,
                Some(false) => eval(no, width, signed, leaves)?,
                None => {
                    let yes = eval(yes, width, signed, leaves)?;
                    let no = eval(no, width, signed, leaves)?;
                    bits::merge(&yes, &no)
                }
            }
        }
        X::Concat(parts) => {
            let mut values = Vec::new();
            for part in parts.iter().rev() {
                values.push(own(leaves, part)?);
            }
            fit_unsigned(Value::concat(values.iter()), width)
        }
        X::Repeat(count, parts) => {
            let mut values = Vec::new();
            for part in parts.iter().rev() {
                values.push(own(leaves, part)?);
            }
            let one = Value::concat(values.iter());
            let all: Vec<&Value> = (0..*count).map(|_| &one).collect();
            fit_unsigned(Value::concat(all), width)
        }
    })
}

/// Where index `at` of a range declared `[msb:lsb]` is, from bit 0.
pub fn place(at: i64, msb: i64, lsb: i64) -> i64 {
    if msb >= lsb { at - lsb } else { lsb - at }
}

fn fit_unsigned(value: Value, width: u32) -> Value {
    bits::resize(&value, width, false)
}

fn binary(
    left: &Node,
    op: &str,
    right: &Node,
    width: u32,
    signed: bool,
    leaves: &mut dyn Leaves,
) -> Result<Value, String> {
    let both = |leaves: &mut dyn Leaves| -> Result<(Value, Value), String> {
        Ok((
            eval(left, width, signed, leaves)?,
            eval(right, width, signed, leaves)?,
        ))
    };
    // A comparison: the operands at the wider of their widths.
    let compared = |leaves: &mut dyn Leaves| -> Result<(Value, Value, bool), String> {
        let wide = left.width.max(right.width);
        let sign = left.signed && right.signed;
        Ok((
            eval(left, wide, sign, leaves)?,
            eval(right, wide, sign, leaves)?,
            sign,
        ))
    };
    let one_bit = |value: Option<bool>| bits::resize(&bits::bool_value(value), width, false);
    Ok(match op {
        "+" => {
            let (a, b) = both(leaves)?;
            bits::add(&a, &b)
        }
        "-" => {
            let (a, b) = both(leaves)?;
            bits::sub(&a, &b)
        }
        "*" => {
            let (a, b) = both(leaves)?;
            bits::mul(&a, &b)
        }
        "/" | "%" => {
            let (a, b) = both(leaves)?;
            bits::divide(&a, &b, signed, op == "%")
        }
        "&" => {
            let (a, b) = both(leaves)?;
            bits::and(&a, &b)
        }
        "|" => {
            let (a, b) = both(leaves)?;
            bits::or(&a, &b)
        }
        "^" => {
            let (a, b) = both(leaves)?;
            bits::xor(&a, &b)
        }
        "~^" | "^~" => {
            let (a, b) = both(leaves)?;
            bits::not(&bits::xor(&a, &b))
        }
        "**" => {
            let base = eval(left, width, signed, leaves)?;
            let exponent = eval(right, right.width, right.signed, leaves)?;
            bits::power(&base, &exponent, signed, right.signed)
        }
        "<<" | ">>" | "<<<" | ">>>" => {
            let value = eval(left, width, signed, leaves)?;
            let amount = eval(right, right.width, false, leaves)?;
            bits::shift(&value, &amount, op, signed)
        }
        "==" | "!=" => {
            let (a, b, _) = compared(leaves)?;
            let same = bits::equal(&a, &b);
            one_bit(if op == "==" { same } else { same.map(|on| !on) })
        }
        "===" | "!==" => {
            let (a, b, _) = compared(leaves)?;
            let same = bits::same(&a, &b);
            one_bit(Some(if op == "===" { same } else { !same }))
        }
        "<" | "<=" | ">" | ">=" => {
            let (a, b, sign) = compared(leaves)?;
            one_bit(bits::compare(&a, &b, op, sign))
        }
        "&&" | "||" => {
            let a = bits::truth(&eval(left, left.width, left.signed, leaves)?);
            // `&&` stops at a false left side, `||` at a true one.
            if op == "&&" && a == Some(false) {
                return Ok(one_bit(Some(false)));
            }
            if op == "||" && a == Some(true) {
                return Ok(one_bit(Some(true)));
            }
            let b = bits::truth(&eval(right, right.width, right.signed, leaves)?);
            let result = match op {
                "&&" => match (a, b) {
                    (_, Some(false)) => Some(false),
                    (Some(true), Some(true)) => Some(true),
                    _ => None,
                },
                _ => match (a, b) {
                    (_, Some(true)) => Some(true),
                    (Some(false), Some(false)) => Some(false),
                    _ => None,
                },
            };
            one_bit(result)
        }
        other => return Err(format!("`{other}` is not taken")),
    })
}

/// How a `case` item matches its subject: exactly, or with `z` (and `?`)
/// as anything (`casez`), or `x` and `z` (`casex`).
pub fn case_matches(kind: &str, subject: &Value, item: &Value) -> bool {
    if kind == "case" {
        return bits::same(subject, item);
    }
    subject.bits().zip(item.bits()).all(|(a, b)| {
        let wild = |bit: Bit| bit == Bit::Z || (kind == "casex" && bit == Bit::X);
        wild(a) || wild(b) || a == b
    })
}
