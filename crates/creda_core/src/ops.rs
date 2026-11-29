//! Verilog's operators on 4-state values of any width: an X or Z anywhere
//! in an arithmetic operand makes all X; the logic operators go bit by
//! bit, a known 0 winning an `&` and a known 1 an `|`. What a testbench
//! works out, and what a design's constants are folded with.

use crate::value::{Bit, Value, words};

pub fn all_x(width: u32) -> Value {
    Value::filled(width, Bit::X)
}

fn planes(value: &Value) -> (Vec<u64>, Vec<u64>) {
    (value.a_words().to_vec(), value.b_words().to_vec())
}

/// The value's words if every bit is known.
pub fn known(value: &Value) -> Option<Vec<u64>> {
    value.is_known().then(|| value.a_words().to_vec())
}

pub fn from_words(width: u32, mut words_: Vec<u64>) -> Value {
    words_.resize(words(width), 0);
    let zero = vec![0; words(width)];
    Value::from_planes(width, words_, zero)
}

pub fn from_i64(width: u32, number: i64) -> Value {
    let mut all = vec![number as u64; words(width).max(1)];
    for word in all.iter_mut().skip(1) {
        *word = if number < 0 { u64::MAX } else { 0 };
    }
    all.truncate(words(width));
    from_words(width, all)
}

/// The top bit, if there is one.
fn top(value: &Value) -> Bit {
    if value.width() == 0 {
        Bit::Zero
    } else {
        value.bit(value.width() - 1)
    }
}

/// To `width` bits: cut, or extended by zeros, or by the top bit if
/// `signed`.
pub fn resize(value: &Value, width: u32, signed: bool) -> Value {
    if value.width() == width {
        return value.clone();
    }
    let fill = if signed { top(value) } else { Bit::Zero };
    let have = value.width();
    if width < have {
        let (mut a, mut b) = planes(value);
        a.truncate(words(width));
        b.truncate(words(width));
        return Value::from_planes(width, a, b);
    }
    // Whole words, then the fill above.
    let (mut a, mut b) = planes(value);
    a.resize(words(width), 0);
    b.resize(words(width), 0);
    let mut out = Value::from_planes(width, a, b);
    if fill != Bit::Zero {
        for index in have..width {
            out.set_bit(index, fill);
        }
    }
    out
}

/// Whether a value is true: `Some(true)` if a bit is 1, `Some(false)` if
/// all are 0, else unknown.
pub fn truth(value: &Value) -> Option<bool> {
    let a = value.a_words();
    let b = value.b_words();
    if a.iter().zip(b).any(|(a, b)| a & !b != 0) {
        return Some(true);
    }
    if b.iter().all(|&word| word == 0) {
        return Some(false);
    }
    None
}

pub fn bool_value(value: Option<bool>) -> Value {
    match value {
        Some(true) => Value::from_u64(1, 1),
        Some(false) => Value::zeros(1),
        None => all_x(1),
    }
}

/// Known zeros and ones of a value, each a mask.
fn zeros_ones(value: &Value) -> (Vec<u64>, Vec<u64>) {
    let a = value.a_words();
    let b = value.b_words();
    let zeros = a.iter().zip(b).map(|(a, b)| !a & !b).collect();
    let ones = a.iter().zip(b).map(|(a, b)| a & !b).collect();
    (zeros, ones)
}

/// From masks of known zeros and ones: what is neither is X.
fn from_zeros_ones(width: u32, zeros: &[u64], ones: &[u64]) -> Value {
    let a: Vec<u64> = zeros.iter().zip(ones).map(|(z, o)| !z | o).collect();
    let b: Vec<u64> = zeros.iter().zip(ones).map(|(z, o)| !(z | o)).collect();
    Value::from_planes(width, a, b)
}

pub fn and(left: &Value, right: &Value) -> Value {
    let (lz, lo) = zeros_ones(left);
    let (rz, ro) = zeros_ones(right);
    let zeros: Vec<u64> = lz.iter().zip(&rz).map(|(a, b)| a | b).collect();
    let ones: Vec<u64> = lo.iter().zip(&ro).map(|(a, b)| a & b).collect();
    from_zeros_ones(left.width(), &zeros, &ones)
}

pub fn or(left: &Value, right: &Value) -> Value {
    let (lz, lo) = zeros_ones(left);
    let (rz, ro) = zeros_ones(right);
    let zeros: Vec<u64> = lz.iter().zip(&rz).map(|(a, b)| a & b).collect();
    let ones: Vec<u64> = lo.iter().zip(&ro).map(|(a, b)| a | b).collect();
    from_zeros_ones(left.width(), &zeros, &ones)
}

pub fn xor(left: &Value, right: &Value) -> Value {
    let unknown: Vec<u64> = left
        .b_words()
        .iter()
        .zip(right.b_words())
        .map(|(a, b)| a | b)
        .collect();
    let a: Vec<u64> = left
        .a_words()
        .iter()
        .zip(right.a_words())
        .zip(&unknown)
        .map(|((a, b), u)| (a ^ b) | u)
        .collect();
    Value::from_planes(left.width(), a, unknown)
}

pub fn not(value: &Value) -> Value {
    let (zeros, ones) = zeros_ones(value);
    from_zeros_ones(value.width(), &ones, &zeros)
}

/// `&`, `|`, `^` of all of a value's bits, and their inverses.
pub fn reduce(op: &str, value: &Value) -> Value {
    let width = value.width();
    let bits: Vec<Bit> = value.bits().collect();
    let result = match op.trim_start_matches('~') {
        "&" => {
            if bits.contains(&Bit::Zero) {
                Some(false)
            } else if bits.iter().all(|bit| *bit == Bit::One) {
                Some(true)
            } else {
                None
            }
        }
        "|" => {
            if bits.contains(&Bit::One) {
                Some(true)
            } else if bits.iter().all(|bit| *bit == Bit::Zero) {
                Some(false)
            } else {
                None
            }
        }
        _ => {
            if value.is_known() {
                Some(
                    value
                        .a_words()
                        .iter()
                        .map(|word| word.count_ones())
                        .sum::<u32>()
                        % 2
                        == 1,
                )
            } else {
                None
            }
        }
    };
    let _ = width;
    let result = if op.starts_with('~') {
        result.map(|on| !on)
    } else {
        result
    };
    bool_value(result)
}

fn add_words(left: &[u64], right: &[u64]) -> Vec<u64> {
    let mut carry = 0u128;
    left.iter()
        .zip(right)
        .map(|(a, b)| {
            let sum = u128::from(*a) + u128::from(*b) + carry;
            carry = sum >> 64;
            sum as u64
        })
        .collect()
}

fn negate_words(value: &[u64]) -> Vec<u64> {
    let inverted: Vec<u64> = value.iter().map(|word| !word).collect();
    let mut one = vec![0; value.len()];
    if let Some(first) = one.first_mut() {
        *first = 1;
    }
    add_words(&inverted, &one)
}

pub fn add(left: &Value, right: &Value) -> Value {
    let width = left.width();
    match (known(left), known(right)) {
        (Some(a), Some(b)) => from_words(width, add_words(&a, &b)),
        _ => all_x(width),
    }
}

pub fn sub(left: &Value, right: &Value) -> Value {
    let width = left.width();
    match (known(left), known(right)) {
        (Some(a), Some(b)) => from_words(width, add_words(&a, &negate_words(&b))),
        _ => all_x(width),
    }
}

pub fn neg(value: &Value) -> Value {
    match known(value) {
        Some(words_) => from_words(value.width(), negate_words(&words_)),
        None => all_x(value.width()),
    }
}

fn mul_words(left: &[u64], right: &[u64]) -> Vec<u64> {
    let mut out = vec![0u64; left.len()];
    for (i, a) in left.iter().enumerate() {
        let mut carry = 0u128;
        for (j, b) in right.iter().enumerate() {
            if i + j >= out.len() {
                break;
            }
            let sum = u128::from(out[i + j]) + u128::from(*a) * u128::from(*b) + carry;
            out[i + j] = sum as u64;
            carry = sum >> 64;
        }
    }
    out
}

pub fn mul(left: &Value, right: &Value) -> Value {
    let width = left.width();
    match (known(left), known(right)) {
        (Some(a), Some(b)) => from_words(width, mul_words(&a, &b)),
        _ => all_x(width),
    }
}

/// Unsigned division of whole words, bit by bit: quotient and remainder.
fn divide_words(dividend: &[u64], divisor: &[u64]) -> (Vec<u64>, Vec<u64>) {
    let size = dividend.len();
    let bits = size * 64;
    let mut quotient = vec![0u64; size];
    let mut remainder = vec![0u64; size];
    let greater_or_equal = |a: &[u64], b: &[u64]| {
        for (x, y) in a.iter().rev().zip(b.iter().rev()) {
            if x != y {
                return x > y;
            }
        }
        true
    };
    for index in (0..bits).rev() {
        // remainder = remainder << 1 | bit
        let mut carry = (dividend[index / 64] >> (index % 64)) & 1;
        for word in remainder.iter_mut() {
            let next = *word >> 63;
            *word = (*word << 1) | carry;
            carry = next;
        }
        if greater_or_equal(&remainder, divisor) {
            remainder = add_words(&remainder, &negate_words(divisor));
            quotient[index / 64] |= 1 << (index % 64);
        }
    }
    (quotient, remainder)
}

fn negative(value: &Value, signed: bool) -> bool {
    signed && top(value) == Bit::One
}

fn magnitude(value: &Value, signed: bool) -> Vec<u64> {
    let words_ = value.a_words().to_vec();
    if negative(value, signed) {
        // Cut to the value's width: the words go on above it.
        from_words(value.width(), negate_words(&words_))
            .a_words()
            .to_vec()
    } else {
        words_
    }
}

/// `/` and `%`: X if either is unknown or the divisor is zero.
pub fn divide(left: &Value, right: &Value, signed: bool, remainder: bool) -> Value {
    let width = left.width();
    if !left.is_known() || !right.is_known() || right.a_words().iter().all(|&word| word == 0) {
        return all_x(width);
    }
    let (q, r) = divide_words(&magnitude(left, signed), &magnitude(right, signed));
    let (result, flip) = if remainder {
        (r, negative(left, signed))
    } else {
        (q, negative(left, signed) != negative(right, signed))
    };
    let result = if flip { negate_words(&result) } else { result };
    from_words(width, result)
}

/// `**`: the width is the base's.
pub fn power(base: &Value, exponent: &Value, base_signed: bool, exponent_signed: bool) -> Value {
    let width = base.width();
    if !base.is_known() || !exponent.is_known() {
        return all_x(width);
    }
    if negative(exponent, exponent_signed) {
        // Only 1 and -1 have whole powers below zero.
        let one = from_words(width, vec![1]);
        let minus_one = from_i64(width, -1);
        if *base == one {
            return one;
        }
        if base_signed && *base == minus_one {
            let odd = exponent.a_words().first().is_some_and(|word| word & 1 == 1);
            return if odd { minus_one } else { one };
        }
        if base.a_words().iter().all(|&word| word == 0) {
            return all_x(width);
        }
        return Value::zeros(width);
    }
    let mut result = from_words(width, vec![1]);
    let mut square = base.clone();
    let bits = exponent.width();
    for index in 0..bits {
        if exponent.bit(index) == Bit::One {
            result = mul(&result, &square);
        }
        square = mul(&square, &square);
    }
    result
}

pub fn shift(value: &Value, amount: &Value, op: &str, signed: bool) -> Value {
    let width = value.width();
    let Some(amount) = known(amount) else {
        return all_x(width);
    };
    let by = if amount.iter().skip(1).any(|&word| word != 0)
        || amount.first().copied().unwrap_or(0) > u64::from(u32::MAX)
    {
        u64::from(width)
    } else {
        amount.first().copied().unwrap_or(0)
    };
    let by = by.min(u64::from(width)) as u32;
    let fill = if op == ">>>" && signed {
        top(value)
    } else {
        Bit::Zero
    };
    let left = matches!(op, "<<" | "<<<");
    Value::from_bits((0..width).map(|index| {
        if left {
            if index >= by {
                value.bit(index - by)
            } else {
                Bit::Zero
            }
        } else if index + by < width {
            value.bit(index + by)
        } else {
            fill
        }
    }))
}

/// `===`: the same bits, X and Z as themselves.
pub fn same(left: &Value, right: &Value) -> bool {
    left.a_words() == right.a_words() && left.b_words() == right.b_words()
}

/// `==`: unknown if an unknown bit could make a difference.
pub fn equal(left: &Value, right: &Value) -> Option<bool> {
    let (lz, lo) = zeros_ones(left);
    let (rz, ro) = zeros_ones(right);
    let differ =
        lz.iter().zip(&ro).any(|(a, b)| a & b != 0) || lo.iter().zip(&rz).any(|(a, b)| a & b != 0);
    if differ {
        return Some(false);
    }
    if left.is_known() && right.is_known() {
        Some(true)
    } else {
        None
    }
}

/// `<` and the rest: unknown if either is.
pub fn compare(left: &Value, right: &Value, op: &str, signed: bool) -> Option<bool> {
    if !left.is_known() || !right.is_known() {
        return None;
    }
    let ordering = {
        let (ln, rn) = (negative(left, signed), negative(right, signed));
        if ln != rn {
            if ln {
                std::cmp::Ordering::Less
            } else {
                std::cmp::Ordering::Greater
            }
        } else {
            let a = left.a_words();
            let b = right.a_words();
            a.iter().rev().cmp(b.iter().rev())
        }
    };
    Some(match op {
        "<" => ordering.is_lt(),
        "<=" => ordering.is_le(),
        ">" => ordering.is_gt(),
        _ => ordering.is_ge(),
    })
}

/// `c ? a : b` with `c` unknown: bits the two agree on, else X.
pub fn merge(left: &Value, right: &Value) -> Value {
    Value::from_bits(
        left.bits()
            .zip(right.bits())
            .map(|(a, b)| if a == b && a.is_known() { a } else { Bit::X }),
    )
}

/// The value as an index, if it is known and fits.
pub fn index(value: &Value, signed: bool) -> Option<i64> {
    let words_ = known(value)?;
    if negative(value, signed) {
        let magnitude = negate_words(resize(value, 64, true).a_words());
        return Some(-(magnitude[0] as i64));
    }
    if words_.iter().skip(1).any(|&word| word != 0)
        || words_.first().copied().unwrap_or(0) > i64::MAX as u64
    {
        return None;
    }
    Some(words_.first().copied().unwrap_or(0) as i64)
}

/// A value as a signed number, if it is known and fits in 64 bits.
pub fn to_i64(value: &Value, signed: bool) -> Option<i64> {
    index(value, signed)
}

/// `width` bits from bit `low` (which may be below 0 or past the top:
/// those bits are X).
pub fn bits_from(value: &Value, low: i64, width: u32) -> Value {
    Value::from_bits((0..i64::from(width)).map(|offset| {
        let at = low + offset;
        if at >= 0 && at < i64::from(value.width()) {
            value.bit(at as u32)
        } else {
            Bit::X
        }
    }))
}

/// A string's bytes as a value, the last character in the low byte.
pub fn from_string(text: &[u8]) -> Value {
    let width = (text.len() * 8).max(8) as u32;
    let mut out = Value::zeros(width);
    for (at, byte) in text.iter().rev().enumerate() {
        for bit in 0..8 {
            if byte >> bit & 1 == 1 {
                out.set_bit((at * 8 + bit) as u32, Bit::One);
            }
        }
    }
    out
}

/// A number as written, as a value and whether it is signed.
pub fn number(text: &str) -> Option<(Value, bool)> {
    let text = text.replace('_', "");
    let Some(quote) = text.find('\'') else {
        // A plain decimal: 32 bits at least, signed.
        let value: u128 = text.parse().ok()?;
        let width = (128 - value.leading_zeros()).max(32);
        let words = vec![value as u64, (value >> 64) as u64];
        return Some((resize(&from_words(128, words), width, false), true));
    };
    let size = &text[..quote];
    let rest = &text[quote + 1..];
    // `'0`, `'1`, `'x`, `'z`: every bit so.
    if rest.len() == 1 && size.is_empty() {
        let bit = Bit::from_char(rest.chars().next()?)?;
        let bit = if rest == "1" { Bit::One } else { bit };
        return Some((Value::filled(1, bit), false));
    }
    let (signed, rest) = match rest.strip_prefix(['s', 'S']) {
        Some(rest) => (true, rest),
        None => (false, rest),
    };
    let base = rest.chars().next()?.to_ascii_lowercase();
    let digits = rest[1..].to_ascii_lowercase();
    let per = match base {
        'b' => 1,
        'o' => 3,
        'h' => 4,
        'd' => 0,
        _ => return None,
    };
    let mut bits_: Vec<Bit> = Vec::new();
    if per == 0 {
        if let Some(bit) = digits
            .chars()
            .next()
            .and_then(Bit::from_char)
            .filter(|_| digits.len() == 1 && !digits.starts_with(['0', '1']))
        {
            bits_ = vec![bit; 32];
        } else {
            let value: u128 = digits.parse().ok()?;
            for at in 0..128 {
                bits_.push(if value >> at & 1 == 1 {
                    Bit::One
                } else {
                    Bit::Zero
                });
            }
        }
    } else {
        for ch in digits.chars().rev() {
            let chunk: Vec<Bit> = match ch {
                'x' => vec![Bit::X; per],
                'z' | '?' => vec![Bit::Z; per],
                _ => {
                    let digit = ch.to_digit(1 << per)?;
                    (0..per)
                        .map(|at| {
                            if digit >> at & 1 == 1 {
                                Bit::One
                            } else {
                                Bit::Zero
                            }
                        })
                        .collect()
                }
            };
            bits_.extend(chunk);
        }
    }
    let width: u32 = if size.is_empty() {
        32.max(bits_.len().min(32) as u32)
    } else {
        size.parse().ok()?
    };
    // Extended by zeros, or by the top digit's X or Z.
    let top = bits_.last().copied().unwrap_or(Bit::Zero);
    let fill = if matches!(top, Bit::X | Bit::Z) {
        top
    } else {
        Bit::Zero
    };
    let mut out: Vec<Bit> = bits_.into_iter().take(width as usize).collect();
    while out.len() < width as usize {
        out.push(fill);
    }
    Some((Value::from_bits(out), signed))
}
