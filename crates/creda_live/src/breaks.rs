//! Breakpoints: conditions on a signal that stop a run when they come
//! true, as a debugger's hardware breakpoints and watchpoints do. Each
//! is checked once a clock cycle, after the cycle has run, so a run at
//! full speed stops on the cycle it happens in.
//!
//! A condition on the value (`== 0x100`, `!= 0`, `> 9`, `< 3`, `unknown`)
//! stops a run when it becomes true: not on every cycle it stays true, so
//! a run started where it holds goes on until it holds again. `changes`
//! stops on any change of the value, `rises` and `falls` on an edge of a
//! one-bit signal.

use creda_core::value::{Bit, Value};

use crate::Session;

/// What a breakpoint waits for.
#[derive(Clone, Debug, PartialEq)]
pub enum When {
    /// The value comes to be this.
    Is(Value),
    /// The value comes to be other than this.
    IsNot(Value),
    /// The value, as a number, comes to be more than this.
    Above(u64),
    /// The value, as a number, comes to be less than this.
    Below(u64),
    /// The value, as a number, comes to be this or more.
    AtLeast(u64),
    /// The value, as a number, comes to be this or less.
    AtMost(u64),
    /// A bit of the value comes to be unknown (X or Z).
    Unknown,
    /// The value changes, in any way.
    Changes,
    /// A one-bit signal goes from 0 to 1.
    Rises,
    /// A one-bit signal goes from 1 to 0.
    Falls,
}

/// A breakpoint: on a signal by its name, as `cpu.pc` or the way to a
/// wire inside a Verilog block; what it waits for, as it was written;
/// whether it is on; and how often it has stopped a run.
#[derive(Clone, Debug, PartialEq)]
pub struct Breakpoint {
    pub id: u32,
    pub signal: String,
    pub condition: String,
    pub when: When,
    pub enabled: bool,
    pub hits: u64,
}

/// A breakpoint that came true: which, the value then and the time.
#[derive(Clone, Debug, PartialEq)]
pub struct Hit {
    pub id: u32,
    pub signal: String,
    pub condition: String,
    pub value: Value,
    pub time: u64,
}

/// Where a signal is read from: its place among the session's signals,
/// or by its name, a wire inside a Verilog block.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Place {
    Signal(usize),
    Net,
}

/// The breakpoints of a simulation.
#[derive(Clone, Debug, Default)]
pub struct Breakpoints {
    list: Vec<Breakpoint>,
    next: u32,
    /// Each breakpoint's last look: the value, and whether its condition
    /// held.
    last: Vec<Option<(Value, bool)>>,
    places: Vec<Option<Place>>,
}

impl Breakpoints {
    pub fn list(&self) -> &[Breakpoint] {
        &self.list
    }

    /// Whether any breakpoint is on: if none is, a run need not look.
    pub fn any(&self) -> bool {
        self.list.iter().any(|breakpoint| breakpoint.enabled)
    }

    /// Adds a breakpoint on a signal of the session; its number.
    pub fn add(&mut self, session: &Session, signal: &str, condition: &str) -> Result<u32, String> {
        let signal = signal.trim();
        let value = read(session, signal, None)
            .map(|(value, _)| value)
            .ok_or_else(|| format!("there is no signal `{signal}`"))?;
        let when = parse(condition, value.width())?;
        self.next += 1;
        let id = self.next;
        self.list.push(Breakpoint {
            id,
            signal: signal.to_owned(),
            condition: condition.trim().to_owned(),
            when,
            enabled: true,
            hits: 0,
        });
        self.last.push(None);
        self.places.push(None);
        self.prime(session);
        Ok(id)
    }

    /// Takes a breakpoint away; whether it was there.
    pub fn remove(&mut self, id: u32) -> bool {
        let Some(at) = self.list.iter().position(|breakpoint| breakpoint.id == id) else {
            return false;
        };
        self.list.remove(at);
        self.last.remove(at);
        self.places.remove(at);
        true
    }

    /// Turns a breakpoint on or off; whether it was there.
    pub fn enable(&mut self, id: u32, on: bool) -> bool {
        match self.list.iter_mut().find(|breakpoint| breakpoint.id == id) {
            Some(breakpoint) => {
                breakpoint.enabled = on;
                true
            }
            None => false,
        }
    }

    /// Looks at every signal as it is now, before a run: what came true
    /// before it is not what stops it.
    pub fn prime(&mut self, session: &Session) {
        for at in 0..self.list.len() {
            let found = read(session, &self.list[at].signal, self.places[at]);
            self.last[at] = found.map(|(value, place)| {
                self.places[at] = Some(place);
                let holds = holds(&self.list[at].when, &value, None);
                (value, holds)
            });
        }
    }

    /// Looks at every breakpoint that is on, after a cycle: the first
    /// that came true, if any did. Every one that did counts a hit.
    pub fn check(&mut self, session: &Session) -> Option<Hit> {
        let mut first = None;
        for at in 0..self.list.len() {
            if !self.list[at].enabled {
                continue;
            }
            let Some((value, place)) = read(session, &self.list[at].signal, self.places[at]) else {
                continue;
            };
            self.places[at] = Some(place);
            let before = self.last[at].as_ref();
            let now = holds(&self.list[at].when, &value, before.map(|(value, _)| value));
            let fired = match self.list[at].when {
                When::Changes | When::Rises | When::Falls => now,
                _ => now && !before.is_some_and(|(_, held)| *held),
            };
            if fired {
                let breakpoint = &mut self.list[at];
                breakpoint.hits += 1;
                if first.is_none() {
                    first = Some(Hit {
                        id: breakpoint.id,
                        signal: breakpoint.signal.clone(),
                        condition: breakpoint.condition.clone(),
                        value: value.clone(),
                        time: session.time(),
                    });
                }
            }
            self.last[at] = Some((value, now));
        }
        first
    }
}

/// A signal's value now, and where it was found. The place found before
/// is tried first, and kept if the signal there still has the name.
fn read(session: &Session, name: &str, place: Option<Place>) -> Option<(Value, Place)> {
    let signals = session.signals();
    if let Some(Place::Signal(number)) = place
        && signals
            .get(number)
            .is_some_and(|signal| signal.name == name)
    {
        return Some((session.value(number), Place::Signal(number)));
    }
    if let Some(number) = signals.iter().position(|signal| signal.name == name) {
        return Some((session.value(number), Place::Signal(number)));
    }
    session.value_of(name).map(|value| (value, Place::Net))
}

/// Whether a condition holds of a value; `before`, the value a cycle
/// ago, for those on a change.
fn holds(when: &When, value: &Value, before: Option<&Value>) -> bool {
    match when {
        When::Is(wanted) => value == wanted,
        When::IsNot(wanted) => value.is_known() && value != wanted,
        When::Above(limit) => number(value).is_some_and(|number| number > *limit),
        When::Below(limit) => number(value).is_some_and(|number| number < *limit),
        When::AtLeast(limit) => number(value).is_some_and(|number| number >= *limit),
        When::AtMost(limit) => number(value).is_some_and(|number| number <= *limit),
        When::Unknown => !value.is_known(),
        When::Changes => before.is_some_and(|before| before != value),
        When::Rises => {
            before.is_some_and(|before| before.bit(0) == Bit::Zero) && value.bit(0) == Bit::One
        }
        When::Falls => {
            before.is_some_and(|before| before.bit(0) == Bit::One) && value.bit(0) == Bit::Zero
        }
    }
}

fn number(value: &Value) -> Option<u64> {
    if value.width() > 64 {
        // Wider: a number only if what is above 64 bits is zero.
        let high_zero = (64..value.width()).all(|bit| value.bit(bit) == Bit::Zero);
        return high_zero.then(|| value.slice(0, 64).to_u64()).flatten();
    }
    value.to_u64()
}

/// A condition as written: `== 0x100`, `= 5`, `!= 0`, `> 9`, `< 3`,
/// `unknown`, `changes`, `rises`, `falls`; a number alone means `==`.
/// Numbers are decimal, or hex with `0x` or `'h`, or binary with `0b` or
/// `'b`, with `_` between digits as one likes.
pub fn parse(condition: &str, width: u32) -> Result<When, String> {
    let text = condition.trim();
    let word = text.to_ascii_lowercase();
    match word.as_str() {
        "changes" | "change" | "changed" => return Ok(When::Changes),
        "rises" | "rise" | "posedge" | "rising" => return one_bit(width, When::Rises),
        "falls" | "fall" | "negedge" | "falling" => return one_bit(width, When::Falls),
        "unknown" | "is unknown" | "x" | "is x" => return Ok(When::Unknown),
        "" => {
            return Err(
                "say what to wait for: == 0x10, != 0, > 9, < 3, changes, rises, falls or unknown"
                    .to_owned(),
            );
        }
        _ => {}
    }
    let (operator, rest) = ["==", "!=", ">=", "<=", "=", ">", "<"]
        .iter()
        .find_map(|operator| text.strip_prefix(operator).map(|rest| (*operator, rest)))
        .unwrap_or(("==", text));
    let rest = rest.trim();
    match operator {
        "==" | "=" => Ok(When::Is(value_of(rest, width)?)),
        "!=" => Ok(When::IsNot(value_of(rest, width)?)),
        ">" => Ok(When::Above(small(rest, width)?)),
        "<" => Ok(When::Below(small(rest, width)?)),
        ">=" => Ok(When::AtLeast(small(rest, width)?)),
        "<=" => Ok(When::AtMost(small(rest, width)?)),
        _ => unreachable!(),
    }
}

fn one_bit(width: u32, when: When) -> Result<When, String> {
    if width == 1 {
        Ok(when)
    } else {
        Err(format!(
            "rises and falls are for a one-bit signal; this one is {width} bits: use changes, or == a value"
        ))
    }
}

fn small(text: &str, width: u32) -> Result<u64, String> {
    let value = value_of(text, width.min(64))?;
    value
        .to_u64()
        .ok_or_else(|| format!("`{text}` is not a number"))
}

/// A number as a value of the signal's width: too wide a number is said
/// to be so.
pub fn value_of(text: &str, width: u32) -> Result<Value, String> {
    let clean: String = text
        .trim()
        .chars()
        .filter(|character| *character != '_')
        .collect();
    let lower = clean.to_ascii_lowercase();
    // `8'hff`: the width given is the signal's anyway
    let lower = match lower.find('\'') {
        Some(at) => lower[at..].to_owned(),
        None => lower,
    };
    let (radix, digits) = if let Some(digits) = lower
        .strip_prefix("0x")
        .or_else(|| lower.strip_prefix("'h"))
    {
        (16, digits)
    } else if let Some(digits) = lower
        .strip_prefix("0b")
        .or_else(|| lower.strip_prefix("'b"))
    {
        (2, digits)
    } else if let Some(digits) = lower.strip_prefix("'d") {
        (10, digits)
    } else {
        (10, lower.as_str())
    };
    if digits.is_empty() {
        return Err(format!("`{text}` is not a number"));
    }
    // digits into bits, least first, as wide as they need
    let mut bits: Vec<bool> = Vec::new();
    if radix == 10 {
        let mut number: u128 = 0;
        for character in digits.chars() {
            let digit = character
                .to_digit(10)
                .ok_or_else(|| format!("`{text}` is not a number"))?;
            number = number
                .checked_mul(10)
                .and_then(|number| number.checked_add(u128::from(digit)))
                .ok_or_else(|| format!("`{text}` is too big; write it in hex"))?;
        }
        while number > 0 {
            bits.push(number & 1 == 1);
            number >>= 1;
        }
    } else {
        let per = if radix == 16 { 4 } else { 1 };
        for character in digits.chars().rev() {
            let digit = character
                .to_digit(radix)
                .ok_or_else(|| format!("`{text}` is not a number"))?;
            for bit in 0..per {
                bits.push(digit >> bit & 1 == 1);
            }
        }
        while bits.last() == Some(&false) {
            bits.pop();
        }
    }
    if bits.len() > width as usize {
        return Err(format!("`{text}` does not fit in {width} bits"));
    }
    Ok(Value::from_bits((0..width).map(|bit| {
        if bits.get(bit as usize) == Some(&true) {
            Bit::One
        } else {
            Bit::Zero
        }
    })))
}

/// A value in hex, upper case, as the waveform writes it: a digit with an
/// unknown bit in it is `X`, one of high impedance alone `Z`.
pub fn hex(value: &Value) -> String {
    let width = value.width().max(1);
    let digits = width.div_ceil(4);
    (0..digits)
        .rev()
        .map(|digit| {
            let bits: Vec<Bit> = (digit * 4..(digit * 4 + 4).min(width))
                .map(|bit| value.bit(bit))
                .collect();
            if bits.iter().all(|bit| *bit == Bit::Z) {
                'Z'
            } else if bits.iter().any(|bit| matches!(bit, Bit::X | Bit::Z)) {
                'X'
            } else {
                let number = bits.iter().enumerate().fold(0u32, |number, (at, bit)| {
                    number | (u32::from(*bit == Bit::One) << at)
                });
                char::from_digit(number, 16)
                    .unwrap_or('?')
                    .to_ascii_uppercase()
            }
        })
        .collect()
}
