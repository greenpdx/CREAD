//! `$display`'s formats, as Icarus Verilog writes them: `%d` padded to
//! the widest the value could be, `%h` and `%b` a digit for every one
//! the width has, `x` for a digit all unknown and `X` for one partly,
//! `%t` in the simulation's precision twenty wide.

use creda_core::Bit;
use creda_core::value::Value;

use creda_core::ops as bits;

/// What `$display` is given, in order.
pub enum Arg {
    /// A string written in the call: a format.
    Format(String),
    /// A value, and whether it is signed.
    Value(Value, bool),
    /// Nothing between two commas.
    Empty,
}

/// A string literal's text, its escapes taken: quotes and all as written.
pub fn unquote(literal: &str) -> String {
    let inner = literal
        .strip_prefix('"')
        .and_then(|text| text.strip_suffix('"'))
        .unwrap_or(literal);
    let mut out = String::new();
    let mut chars = inner.chars().peekable();
    while let Some(ch) = chars.next() {
        if ch != '\\' {
            out.push(ch);
            continue;
        }
        match chars.next() {
            Some('n') => out.push('\n'),
            Some('t') => out.push('\t'),
            Some('\\') => out.push('\\'),
            Some('"') => out.push('"'),
            Some('a') => out.push('\u{7}'),
            Some(first @ '0'..='7') => {
                let mut code = first.to_digit(8).unwrap();
                for _ in 0..2 {
                    match chars.peek().and_then(|next| next.to_digit(8)) {
                        Some(digit) => {
                            code = code * 8 + digit;
                            chars.next();
                        }
                        None => break,
                    }
                }
                out.push(char::from_u32(code).unwrap_or('?'));
            }
            Some(other) => out.push(other),
            None => out.push('\\'),
        }
    }
    out
}

/// How many decimal digits the largest value of `width` bits has, the
/// sign's place too if signed.
fn decimal_width(width: u32, signed: bool) -> usize {
    if width == 0 {
        return 1;
    }
    let bits = if signed { width - 1 } else { width };
    // The largest: 2^bits - 1 unsigned, 2^bits as a magnitude signed.
    let mut largest = vec![0u64; (bits as usize / 64) + 1];
    largest[bits as usize / 64] |= 1 << (bits % 64);
    let digits = if signed {
        decimal(&largest).len()
    } else {
        let minus_one = bits::sub(
            &bits::from_words(bits + 1, largest),
            &Value::from_u64(bits + 1, 1),
        );
        decimal(minus_one.a_words()).len()
    };
    digits + usize::from(signed)
}

/// Words as a decimal number.
pub fn decimal(words: &[u64]) -> String {
    let mut words: Vec<u64> = words.to_vec();
    let mut digits = Vec::new();
    loop {
        let mut remainder = 0u128;
        for word in words.iter_mut().rev() {
            let current = (remainder << 64) | u128::from(*word);
            *word = (current / 10) as u64;
            remainder = current % 10;
        }
        digits.push(b'0' + remainder as u8);
        if words.iter().all(|&word| word == 0) {
            break;
        }
    }
    digits.reverse();
    String::from_utf8(digits).unwrap()
}

/// The decimal of a value: `x` / `z` if all of it is, `X` / `Z` if some.
fn decimal_of(value: &Value, signed: bool) -> String {
    if !value.is_known() {
        let bits: Vec<Bit> = value.bits().collect();
        let all = |bit: Bit| bits.iter().all(|each| *each == bit);
        return if all(Bit::X) {
            "x".into()
        } else if all(Bit::Z) {
            "z".into()
        } else if bits.contains(&Bit::X) {
            "X".into()
        } else {
            "Z".into()
        };
    }
    let negative = signed && value.width() > 0 && value.bit(value.width() - 1) == Bit::One;
    if negative {
        format!("-{}", decimal(bits::neg(value).a_words()))
    } else {
        decimal(value.a_words())
    }
}

/// Digits of `per` bits each, the top one partly: `x` if all of a digit
/// is unknown, `X` if some is.
fn digits(value: &Value, per: u32) -> String {
    let width = value.width();
    let count = width.div_ceil(per).max(1);
    let mut out = String::new();
    for digit in (0..count).rev() {
        let low = digit * per;
        let bits: Vec<Bit> = (low..(low + per).min(width))
            .map(|at| value.bit(at))
            .collect();
        let all = |bit: Bit| !bits.is_empty() && bits.iter().all(|each| *each == bit);
        let ch = if all(Bit::X) {
            'x'
        } else if all(Bit::Z) {
            'z'
        } else if bits.contains(&Bit::X) {
            'X'
        } else if bits.contains(&Bit::Z) {
            'Z'
        } else {
            let number = bits.iter().enumerate().fold(0u32, |sum, (at, bit)| {
                sum | (u32::from(*bit == Bit::One) << at)
            });
            std::char::from_digit(number, 1 << per).unwrap()
        };
        out.push(ch);
    }
    out
}

/// The bytes of a value, the first from its top: a string.
fn string_of(value: &Value, minimal: bool) -> String {
    let bytes = value.width().div_ceil(8);
    let mut out = String::new();
    let mut leading = true;
    for at in (0..bytes).rev() {
        let mut byte = 0u8;
        for bit in 0..8 {
            let index = at * 8 + bit;
            if index < value.width() && value.bit(index) == Bit::One {
                byte |= 1 << bit;
            }
        }
        if byte == 0 {
            if leading && !minimal {
                out.push(' ');
            }
            continue;
        }
        leading = false;
        out.push(byte as char);
    }
    out
}

struct Spec {
    left: bool,
    zero: bool,
    width: Option<usize>,
    kind: char,
}

fn pad(text: String, spec: &Spec) -> String {
    let Some(width) = spec.width else {
        return text;
    };
    if text.len() >= width {
        return text;
    }
    let fill = width - text.len();
    if spec.left {
        format!("{text}{}", " ".repeat(fill))
    } else if spec.zero {
        format!("{}{text}", "0".repeat(fill))
    } else {
        format!("{}{text}", " ".repeat(fill))
    }
}

fn strip_zeros(text: &str) -> String {
    let trimmed = text.trim_start_matches('0');
    if trimmed.is_empty() {
        "0".into()
    } else {
        trimmed.into()
    }
}

/// One value in a format.
fn one(value: &Value, signed: bool, spec: &Spec, module: &str, scale: u64) -> String {
    let minimal = spec.width == Some(0);
    let natural = match spec.kind {
        'd' => {
            let text = decimal_of(value, signed);
            if minimal || spec.width.is_some() {
                text
            } else {
                format!(
                    "{text:>width$}",
                    width = decimal_width(value.width(), signed)
                )
            }
        }
        'h' | 'x' => {
            let text = digits(value, 4);
            if minimal { strip_zeros(&text) } else { text }
        }
        'o' => {
            let text = digits(value, 3);
            if minimal { strip_zeros(&text) } else { text }
        }
        'b' => {
            let text = digits(value, 1);
            if minimal { strip_zeros(&text) } else { text }
        }
        's' => string_of(value, minimal),
        'c' => {
            let low = bits::resize(value, 8, false);
            ((low.a_words().first().copied().unwrap_or(0) & 0xff) as u8 as char).to_string()
        }
        't' => {
            let scaled = bits::mul(&bits::resize(value, 64, false), &Value::from_u64(64, scale));
            let text = decimal_of(&scaled, false);
            if minimal || spec.width.is_some() {
                text
            } else {
                format!("{text:>20}")
            }
        }
        'm' => module.to_owned(),
        _ => String::new(),
    };
    let spec = Spec {
        width: if minimal { None } else { spec.width },
        ..*spec
    };
    pad(natural, &spec)
}

/// What `$display` writes, with no newline: `module` names `%m`; `scale`
/// is how many of the precision's steps are in a time unit, for `%t`.
pub fn format(args: &[Arg], module: &str, scale: u64, default: char) -> String {
    let mut out = String::new();
    let mut at = 0;
    while at < args.len() {
        match &args[at] {
            Arg::Format(text) => {
                at += 1;
                let mut chars = text.chars().peekable();
                while let Some(ch) = chars.next() {
                    if ch != '%' {
                        out.push(ch);
                        continue;
                    }
                    let mut spec = Spec {
                        left: false,
                        zero: false,
                        width: None,
                        kind: 'd',
                    };
                    if chars.peek() == Some(&'-') {
                        spec.left = true;
                        chars.next();
                    }
                    if chars.peek() == Some(&'0') {
                        spec.zero = true;
                    }
                    let mut number = String::new();
                    while let Some(digit) = chars.peek().filter(|ch| ch.is_ascii_digit()) {
                        number.push(*digit);
                        chars.next();
                    }
                    if !number.is_empty() {
                        spec.width = number.parse().ok();
                    }
                    let Some(kind) = chars.next() else {
                        out.push('%');
                        break;
                    };
                    spec.kind = kind.to_ascii_lowercase();
                    if spec.kind == '%' {
                        out.push('%');
                        continue;
                    }
                    if spec.kind == 'm' {
                        out.push_str(module);
                        continue;
                    }
                    // A value for it: the next argument.
                    match args.get(at) {
                        Some(Arg::Value(value, signed)) => {
                            out.push_str(&one(value, *signed, &spec, module, scale));
                            at += 1;
                        }
                        Some(Arg::Format(text)) => {
                            let value = bits::from_string(text.as_bytes());
                            out.push_str(&one(&value, false, &spec, module, scale));
                            at += 1;
                        }
                        Some(Arg::Empty) => at += 1,
                        None => {}
                    }
                }
            }
            Arg::Value(value, signed) => {
                let spec = Spec {
                    left: false,
                    zero: false,
                    width: None,
                    kind: default,
                };
                out.push_str(&one(value, *signed, &spec, module, scale));
                at += 1;
            }
            Arg::Empty => {
                out.push(' ');
                at += 1;
            }
        }
    }
    out
}
