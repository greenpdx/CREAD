//! A serial console on a simulation: what the design sends on a one bit
//! output, read as a UART's bytes, and what is typed, sent to a one bit
//! input the same way. 8 data bits, least first, no parity, one stop bit;
//! the line idle high.
//!
//! The line out is looked at after every instant at which something
//! changed, so nothing is missed however fast the run goes; a byte is
//! read at the middle of each of its bits. The line in is given its
//! levels at their exact times, as steps of the run like any other, so a
//! bench saved of the run has them.

use std::collections::VecDeque;

use creda_core::value::Value;

use crate::Session;

/// Reads bytes off a line, from its level at times in order.
#[derive(Clone, Debug)]
pub struct Decoder {
    /// Time units a bit.
    bit: u64,
    level: bool,
    /// When the start bit of the byte being read began, and which of its
    /// bits is looked at next: 0 the start bit, 1 to 8 the data, 9 the
    /// stop bit.
    frame: Option<(u64, u32)>,
    byte: u8,
    /// Bytes read whole.
    pub bytes: Vec<u8>,
    /// Bytes whose stop bit was low: dropped, and counted.
    pub broken: u64,
}

impl Decoder {
    pub fn new(bit: u64) -> Self {
        Self {
            bit: bit.max(2),
            level: true,
            frame: None,
            byte: 0,
            bytes: Vec::new(),
            broken: 0,
        }
    }

    /// The line is at `level` from `time` on; times come in order.
    pub fn feed(&mut self, time: u64, level: bool) {
        self.reach(time);
        if self.frame.is_none() && self.level && !level {
            self.frame = Some((time, 0));
            self.byte = 0;
        }
        self.level = level;
    }

    /// Every bit whose middle is before `time` read at the level the line
    /// has held since it last changed.
    pub fn reach(&mut self, time: u64) {
        while let Some((start, index)) = self.frame {
            let middle = start + self.bit / 2 + u64::from(index) * self.bit;
            if middle >= time {
                return;
            }
            match index {
                // The start bit gone: a glitch, not a byte.
                0 if self.level => {
                    self.frame = None;
                    return;
                }
                0 => {}
                1..=8 => self.byte |= u8::from(self.level) << (index - 1),
                _ => {
                    if self.level {
                        self.bytes.push(self.byte);
                    } else {
                        self.broken += 1;
                    }
                    self.frame = None;
                    return;
                }
            }
            self.frame = Some((start, index + 1));
        }
    }
}

/// The levels of a line in, for bytes, from `at` on: each level and the
/// time it starts. The line is left high.
pub fn levels(bytes: &[u8], at: u64, bit: u64) -> Vec<(u64, bool)> {
    let mut out = Vec::with_capacity(bytes.len() * 10);
    let mut time = at;
    for &byte in bytes {
        let bits = std::iter::once(false)
            .chain((0..8).map(|index| byte >> index & 1 == 1))
            .chain(std::iter::once(true));
        for level in bits {
            out.push((time, level));
            time += bit;
        }
    }
    out
}

/// A console on a session: the line out it reads, the line in it drives,
/// and how many cycles of the fastest clock a bit is.
pub struct Console {
    /// The line out: its name, and its place in the session's signals.
    tx: Option<(String, usize)>,
    rx: Option<String>,
    cycles: u64,
    decoder: Decoder,
    /// Levels for the line in not yet given, with their times.
    sending: VecDeque<(u64, bool)>,
    /// How far what was read has been taken.
    taken: usize,
}

impl Console {
    /// A console reading `tx` and driving `rx`, either of which may be
    /// none, a bit `cycles` periods of the fastest clock. Both are of the
    /// top module, one bit wide: `tx` an output (or any port or net),
    /// `rx` an input, which is set high, idle, now.
    pub fn new(
        session: &mut Session,
        tx: Option<&str>,
        rx: Option<&str>,
        cycles: u64,
    ) -> Result<Self, String> {
        if cycles == 0 {
            return Err("a bit is at least one cycle".into());
        }
        let period = session
            .cycle()
            .ok_or("the console needs a clock: make an input one")?;
        let tx = match tx {
            Some(name) => {
                let number = session
                    .signals()
                    .iter()
                    .position(|signal| signal.name == name && signal.path.is_empty())
                    .ok_or_else(|| format!("the top module has no `{name}`"))?;
                if session.signals()[number].width != 1 {
                    return Err(format!(
                        "`{name}` is {} bits wide; a serial line is one bit",
                        session.signals()[number].width
                    ));
                }
                Some((name.to_owned(), number))
            }
            None => None,
        };
        if let Some(name) = rx {
            let input = session
                .inputs()
                .iter()
                .find(|input| input.name == name)
                .ok_or_else(|| format!("the top module has no input `{name}`"))?;
            if input.width != 1 {
                return Err(format!(
                    "`{name}` is {} bits wide; a serial line is one bit",
                    input.width
                ));
            }
            session.set(name, Value::from_u64(1, 1))?;
        }
        let mut console = Self {
            tx,
            rx: rx.map(str::to_owned),
            cycles,
            decoder: Decoder::new(period * cycles),
            sending: VecDeque::new(),
            taken: 0,
        };
        console.look(session);
        Ok(console)
    }

    /// The line out as it is now, told to the decoder.
    fn look(&mut self, session: &Session) {
        if let Some((_, number)) = &self.tx {
            // An unknown level is taken as idle.
            let level = session.value(*number).to_u64() != Some(0);
            self.decoder.feed(session.time(), level);
        }
    }

    /// Bytes to send on the line in, after what is already being sent.
    pub fn send(&mut self, session: &Session, bytes: &[u8]) -> Result<(), String> {
        if self.rx.is_none() {
            return Err("the console has no line in".into());
        }
        let period = session.cycle().ok_or("the console needs a clock")?;
        let from = self
            .sending
            .back()
            .map_or(session.time(), |(time, _)| time + period * self.cycles)
            .max(session.time());
        self.sending
            .extend(levels(bytes, from, period * self.cycles));
        Ok(())
    }

    /// What was still to be sent dropped, and the line out read afresh
    /// from now: after the run is played again from a time past, which
    /// has the levels already given as its own steps.
    pub fn again(&mut self, session: &Session) {
        self.sending.clear();
        self.decoder.frame = None;
        self.decoder.level = true;
        self.look(session);
    }

    /// How many bytes are still to be sent.
    pub fn queued(&self) -> usize {
        self.sending.len() / 10
    }

    /// Moves time on by `units` as `Session::wait` does, the line in given
    /// its levels on the way and the line out read at every instant.
    pub fn wait(&mut self, session: &mut Session, units: u64) -> Result<(), String> {
        let target = session.time() + units;
        loop {
            let next = self
                .sending
                .front()
                .map_or(target, |(time, _)| (*time).clamp(session.time(), target));
            let Self { tx, decoder, .. } = self;
            let tx = tx.as_ref().map(|(_, number)| *number);
            session.wait_with(next - session.time(), &mut |session| {
                if let Some(number) = tx {
                    let level = session.value(number).to_u64() != Some(0);
                    decoder.feed(session.time(), level);
                }
            })?;
            match self.sending.front() {
                Some(&(time, level)) if time <= session.time() => {
                    self.sending.pop_front();
                    if let Some(rx) = &self.rx {
                        session.set(rx, Value::from_u64(1, u64::from(level)))?;
                    }
                    self.look(session);
                }
                _ => {}
            }
            if session.time() >= target {
                self.decoder.reach(target);
                return Ok(());
            }
        }
    }

    /// What has been read since this was last asked, each byte a char.
    pub fn take(&mut self) -> String {
        let new: String = self.decoder.bytes[self.taken..]
            .iter()
            .map(|&byte| char::from(byte))
            .collect();
        self.taken = self.decoder.bytes.len();
        new
    }

    /// Everything read, each byte a char.
    pub fn text(&self) -> String {
        self.decoder
            .bytes
            .iter()
            .map(|&byte| char::from(byte))
            .collect()
    }

    /// Bytes whose stop bit was low.
    pub fn broken(&self) -> u64 {
        self.decoder.broken
    }

    pub fn tx(&self) -> Option<&str> {
        self.tx.as_ref().map(|(name, _)| name.as_str())
    }

    pub fn rx(&self) -> Option<&str> {
        self.rx.as_deref()
    }

    pub fn cycles(&self) -> u64 {
        self.cycles
    }
}
