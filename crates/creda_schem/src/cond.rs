//! The conditions and values of a state machine: small expressions of
//! its inputs, written as in Verilog.
//!
//! `din`, `go & !stop`, `count == 3`, `mode[1]`, `data[3:0]`, `a + b`,
//! `~x`, `x << 2`; numbers as `12`, `0x1f` or `0b101`.
//!
//! Every part has a width of its own, and nothing is widened by where it
//! is used: `a + b` is as wide as the wider of the two, and drops a carry
//! out of the top; a comparison, `!`, `&&` and `||` are one bit; a number
//! is as wide as it needs, and is widened with zeros to meet the other
//! side of an operator. Every value is unsigned. A condition is one bit;
//! a value fits the output it is given to.

use std::collections::BTreeMap;
use std::fmt;

/// An expression, read.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum Cond {
    /// A number, and the width it was given: the fewest bits that hold
    /// it, at least one.
    Number(u64, u32),
    /// An input, by name.
    Input(String),
    /// Bits `high` down to `low` of an input.
    Bits(String, u32, u32),
    Unary(Unary, Box<Cond>),
    Binary(Binary, Box<Cond>, Box<Cond>),
}

#[derive(Copy, Clone, PartialEq, Eq, Debug)]
pub enum Unary {
    /// `!`: 1 if the operand is 0.
    Not,
    /// `~`: each bit turned over.
    Invert,
    /// `-`: the two's complement, as wide as the operand.
    Negate,
}

#[derive(Copy, Clone, PartialEq, Eq, Debug)]
pub enum Binary {
    Or,
    Xor,
    And,
    /// `||` and `&&`: of whether each side is other than 0, one bit.
    LogicOr,
    LogicAnd,
    Eq,
    Ne,
    Lt,
    Le,
    Gt,
    Ge,
    Shl,
    Shr,
    Add,
    Sub,
}

impl Binary {
    fn text(self) -> &'static str {
        match self {
            Binary::Or => "|",
            Binary::Xor => "^",
            Binary::And => "&",
            Binary::LogicOr => "||",
            Binary::LogicAnd => "&&",
            Binary::Eq => "==",
            Binary::Ne => "!=",
            Binary::Lt => "<",
            Binary::Le => "<=",
            Binary::Gt => ">",
            Binary::Ge => ">=",
            Binary::Shl => "<<",
            Binary::Shr => ">>",
            Binary::Add => "+",
            Binary::Sub => "-",
        }
    }

    /// True if the result is one bit, whatever the operands are.
    pub fn is_test(self) -> bool {
        matches!(
            self,
            Binary::LogicOr
                | Binary::LogicAnd
                | Binary::Eq
                | Binary::Ne
                | Binary::Lt
                | Binary::Le
                | Binary::Gt
                | Binary::Ge
        )
    }
}

/// What is wrong with an expression, and at which character, from 0.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct CondError {
    pub at: usize,
    pub what: String,
}

impl fmt::Display for CondError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} at character {}", self.what, self.at + 1)
    }
}

/// The fewest bits that hold a number, at least one.
pub fn bits_for(value: u64) -> u32 {
    (64 - value.leading_zeros()).max(1)
}

/// Reads an expression. Operators bind as in Verilog: unary first, then
/// `+ -`, `<< >>`, `< <= > >=`, `== !=`, `&`, `^`, `|`, `&&`, `||`.
pub fn parse(text: &str) -> Result<Cond, CondError> {
    let mut parser = Parser { text, at: 0 };
    parser.space();
    if parser.at == text.len() {
        return Err(parser.error("nothing is written"));
    }
    let cond = parser.or()?;
    parser.space();
    if parser.at < text.len() {
        return Err(parser.error(&format!("`{}` is not expected here", parser.rest_word())));
    }
    Ok(cond)
}

struct Parser<'a> {
    text: &'a str,
    at: usize,
}

impl Parser<'_> {
    fn error(&self, what: &str) -> CondError {
        CondError {
            at: self.at,
            what: what.to_owned(),
        }
    }

    fn rest(&self) -> &str {
        &self.text[self.at..]
    }

    /// What is next, up to a space: for saying what was not expected.
    fn rest_word(&self) -> &str {
        let rest = self.rest();
        let end = rest.find(char::is_whitespace).unwrap_or(rest.len());
        &rest[..end]
    }

    fn space(&mut self) {
        let rest = self.rest();
        self.at += rest.len() - rest.trim_start().len();
    }

    /// Takes `token` if it is next, and not the start of a longer one
    /// that is also an operator (`&` of `&&`). A level's longer tokens
    /// are tried first (`<=` before `<`), and `<<` is taken by the shifts,
    /// which bind tighter, before a comparison could see it.
    fn take(&mut self, token: &str, not_before: &[char]) -> bool {
        self.space();
        let rest = self.rest();
        if !rest.starts_with(token) {
            return false;
        }
        let after = rest[token.len()..].chars().next();
        if after.is_some_and(|next| not_before.contains(&next)) {
            return false;
        }
        self.at += token.len();
        true
    }

    /// One level of left-associative operators, over the next level.
    fn level(
        &mut self,
        operators: &[(&str, &[char], Binary)],
        next: fn(&mut Self) -> Result<Cond, CondError>,
    ) -> Result<Cond, CondError> {
        let mut left = next(self)?;
        'more: loop {
            for (token, not_before, op) in operators {
                if self.take(token, not_before) {
                    let right = next(self)?;
                    left = Cond::Binary(*op, Box::new(left), Box::new(right));
                    continue 'more;
                }
            }
            return Ok(left);
        }
    }

    fn or(&mut self) -> Result<Cond, CondError> {
        self.level(&[("||", &[], Binary::LogicOr)], Self::and)
    }
    fn and(&mut self) -> Result<Cond, CondError> {
        self.level(&[("&&", &[], Binary::LogicAnd)], Self::bit_or)
    }
    fn bit_or(&mut self) -> Result<Cond, CondError> {
        self.level(&[("|", &['|'], Binary::Or)], Self::bit_xor)
    }
    fn bit_xor(&mut self) -> Result<Cond, CondError> {
        self.level(&[("^", &[], Binary::Xor)], Self::bit_and)
    }
    fn bit_and(&mut self) -> Result<Cond, CondError> {
        self.level(&[("&", &['&'], Binary::And)], Self::equality)
    }
    fn equality(&mut self) -> Result<Cond, CondError> {
        self.level(
            &[("==", &[], Binary::Eq), ("!=", &[], Binary::Ne)],
            Self::relation,
        )
    }
    fn relation(&mut self) -> Result<Cond, CondError> {
        self.level(
            &[
                ("<=", &[], Binary::Le),
                (">=", &[], Binary::Ge),
                ("<", &[], Binary::Lt),
                (">", &[], Binary::Gt),
            ],
            Self::shift,
        )
    }
    fn shift(&mut self) -> Result<Cond, CondError> {
        self.level(
            &[("<<", &[], Binary::Shl), (">>", &[], Binary::Shr)],
            Self::sum,
        )
    }
    fn sum(&mut self) -> Result<Cond, CondError> {
        self.level(
            &[("+", &[], Binary::Add), ("-", &[], Binary::Sub)],
            Self::unary,
        )
    }

    fn unary(&mut self) -> Result<Cond, CondError> {
        for (token, not_before, op) in [
            ("!", &['='][..], Unary::Not),
            ("~", &[][..], Unary::Invert),
            ("-", &[][..], Unary::Negate),
        ] {
            if self.take(token, not_before) {
                let operand = self.unary()?;
                return Ok(Cond::Unary(op, Box::new(operand)));
            }
        }
        self.primary()
    }

    fn number(&mut self) -> Result<u64, CondError> {
        let start = self.at;
        let rest = self.rest();
        let (radix, skip) = match rest.get(..2) {
            Some("0x" | "0X") => (16, 2),
            Some("0b" | "0B") => (2, 2),
            _ => (10, 0),
        };
        let digits: String = rest[skip..]
            .chars()
            .take_while(|c| c.is_ascii_alphanumeric() || *c == '_')
            .collect();
        self.at += skip + digits.len();
        let clean: String = digits.chars().filter(|c| *c != '_').collect();
        if clean.is_empty() {
            return Err(CondError {
                at: start,
                what: "a number has no digits".to_owned(),
            });
        }
        u64::from_str_radix(&clean, radix).map_err(|_| CondError {
            at: start,
            what: format!("`{}` is not a number", &self.text[start..self.at]),
        })
    }

    fn primary(&mut self) -> Result<Cond, CondError> {
        self.space();
        let Some(first) = self.rest().chars().next() else {
            return Err(self.error("the expression ends too soon"));
        };
        if first == '(' {
            self.at += 1;
            let inner = self.or()?;
            if !self.take(")", &[]) {
                return Err(self.error("a `)` is missing"));
            }
            return Ok(inner);
        }
        if first.is_ascii_digit() {
            let value = self.number()?;
            return Ok(Cond::Number(value, bits_for(value)));
        }
        if first.is_ascii_alphabetic() || first == '_' {
            let rest = self.rest();
            let length = rest
                .find(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
                .unwrap_or(rest.len());
            let name = rest[..length].to_owned();
            self.at += length;
            if self.take("[", &[]) {
                self.space();
                let high = self.number()?;
                let low = if self.take(":", &[]) {
                    self.space();
                    self.number()?
                } else {
                    high
                };
                if !self.take("]", &[]) {
                    return Err(self.error("a `]` is missing"));
                }
                let (high, low) = (high.min(u64::from(u32::MAX)), low.min(u64::from(u32::MAX)));
                return Ok(Cond::Bits(name, high as u32, low as u32));
            }
            return Ok(Cond::Input(name));
        }
        Err(self.error(&format!("`{first}` is not expected here")))
    }
}

impl Cond {
    /// Its width, with the inputs as wide as `widths` says: or what is
    /// wrong, an input that is not one, or bits that are not there.
    pub fn width(&self, widths: &BTreeMap<String, u32>) -> Result<u32, String> {
        match self {
            Cond::Number(_, width) => Ok(*width),
            Cond::Input(name) => widths
                .get(name)
                .copied()
                .ok_or_else(|| format!("`{name}` is not an input")),
            Cond::Bits(name, high, low) => {
                let width = *widths
                    .get(name)
                    .ok_or_else(|| format!("`{name}` is not an input"))?;
                if high < low {
                    return Err(format!("`{name}[{high}:{low}]`: the high bit comes first"));
                }
                if *high >= width {
                    return Err(format!(
                        "`{name}` has bits {} to 0, not bit {high}",
                        width - 1
                    ));
                }
                Ok(high - low + 1)
            }
            Cond::Unary(Unary::Not, operand) => operand.width(widths).map(|_| 1),
            Cond::Unary(_, operand) => operand.width(widths),
            Cond::Binary(op, left, right) => {
                let (left, right) = (left.width(widths)?, right.width(widths)?);
                Ok(match op {
                    _ if op.is_test() => 1,
                    Binary::Shl | Binary::Shr => left,
                    _ => left.max(right),
                })
            }
        }
    }

    /// Its value, the inputs as `values` has them; each is taken to the
    /// width `widths` gives it.
    pub fn eval(&self, widths: &BTreeMap<String, u32>, values: &BTreeMap<String, u64>) -> u64 {
        let mask = |width: u32| {
            if width >= 64 {
                u64::MAX
            } else {
                (1u64 << width) - 1
            }
        };
        let width = self.width(widths).unwrap_or(64);
        let value = match self {
            Cond::Number(value, _) => *value,
            Cond::Input(name) => values.get(name).copied().unwrap_or(0),
            Cond::Bits(name, _, low) => {
                let value = values.get(name).copied().unwrap_or(0);
                value.checked_shr(*low).unwrap_or(0)
            }
            Cond::Unary(op, operand) => {
                let value = operand.eval(widths, values);
                match op {
                    Unary::Not => u64::from(value == 0),
                    Unary::Invert => !value,
                    Unary::Negate => value.wrapping_neg(),
                }
            }
            Cond::Binary(op, left, right) => {
                let (a, b) = (left.eval(widths, values), right.eval(widths, values));
                match op {
                    Binary::Or => a | b,
                    Binary::Xor => a ^ b,
                    Binary::And => a & b,
                    Binary::LogicOr => u64::from(a != 0 || b != 0),
                    Binary::LogicAnd => u64::from(a != 0 && b != 0),
                    Binary::Eq => u64::from(a == b),
                    Binary::Ne => u64::from(a != b),
                    Binary::Lt => u64::from(a < b),
                    Binary::Le => u64::from(a <= b),
                    Binary::Gt => u64::from(a > b),
                    Binary::Ge => u64::from(a >= b),
                    Binary::Shl => u32::try_from(b)
                        .ok()
                        .and_then(|b| a.checked_shl(b))
                        .unwrap_or(0),
                    Binary::Shr => u32::try_from(b)
                        .ok()
                        .and_then(|b| a.checked_shr(b))
                        .unwrap_or(0),
                    Binary::Add => a.wrapping_add(b),
                    Binary::Sub => a.wrapping_sub(b),
                }
            }
        };
        value & mask(width)
    }

    /// The names of the inputs it reads.
    pub fn inputs(&self) -> Vec<&str> {
        let mut names = Vec::new();
        self.each_input(&mut |name| names.push(name));
        names
    }

    fn each_input<'a>(&'a self, found: &mut dyn FnMut(&'a str)) {
        match self {
            Cond::Number(..) => {}
            Cond::Input(name) | Cond::Bits(name, ..) => found(name),
            Cond::Unary(_, operand) => operand.each_input(found),
            Cond::Binary(_, left, right) => {
                left.each_input(found);
                right.each_input(found);
            }
        }
    }

    /// As Verilog that keeps the widths this language gives: each part
    /// in braces, which Verilog sizes by the part alone, and numbers with
    /// their widths.
    pub fn verilog(&self) -> String {
        match self {
            Cond::Number(value, width) => format!("{width}'d{value}"),
            Cond::Input(name) => name.clone(),
            Cond::Bits(name, high, low) if high == low => format!("{name}[{high}]"),
            Cond::Bits(name, high, low) => format!("{name}[{high}:{low}]"),
            Cond::Unary(op, operand) => {
                let op = match op {
                    Unary::Not => "!",
                    Unary::Invert => "~",
                    Unary::Negate => "-",
                };
                format!("{{{op}{}}}", operand.verilog())
            }
            Cond::Binary(op, left, right) => {
                format!("{{{} {} {}}}", left.verilog(), op.text(), right.verilog())
            }
        }
    }
}

/// A condition read and checked: one bit, of inputs that are there, not
/// the clock.
pub fn condition(text: &str, widths: &BTreeMap<String, u32>, clock: &str) -> Result<Cond, String> {
    let cond = parse(text).map_err(|error| error.to_string())?;
    reads_no_clock(&cond, clock)?;
    match cond.width(widths)? {
        1 => Ok(cond),
        width => Err(format!(
            "a condition is one bit, and this is {width}: compare it, as `{} != 0`",
            text.trim()
        )),
    }
}

/// A value for an output of `width` bits, read and checked: it fits, and
/// reads inputs that are there, not the clock.
pub fn value(
    text: &str,
    width: u32,
    widths: &BTreeMap<String, u32>,
    clock: &str,
) -> Result<Cond, String> {
    let cond = parse(text).map_err(|error| error.to_string())?;
    reads_no_clock(&cond, clock)?;
    match cond.width(widths)? {
        own if own <= width => Ok(cond),
        own => Err(format!("this is {own} bits, and the output is {width}")),
    }
}

fn reads_no_clock(cond: &Cond, clock: &str) -> Result<(), String> {
    match cond.inputs().contains(&clock) {
        true => Err(format!(
            "`{clock}` is the clock, which moves the machine on and is not read"
        )),
        false => Ok(()),
    }
}
