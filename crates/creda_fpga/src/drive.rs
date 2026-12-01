//! A wrapped design driven through its registers, wherever it is: on an
//! F2 FPGA, through a program of CReda's on the instance; or simulated,
//! standing in for one.
//!
//! - A [`Bus`] does reads, writes and waits on the wrapper's registers, a
//!   batch at a time, so that driving a design far away costs one round
//!   trip for each thing done to it.
//! - The [line protocol](serve) carries a batch as one line of text and its
//!   answers as one line back: what CReda's program on the instance speaks
//!   (`creda_fpga.py`, [`INSTANCE_PROGRAM`]), over SSH; and `creda fpga
//!   serve`, a design simulated, standing in for the FPGA.
//! - A [`Device`] is a design driven through a bus by its map: inputs set,
//!   steps, outputs read.

use std::io::{BufRead, Write};

use serde_json::Value;

use crate::{ID, REG_CONTROL, REG_CYCLES_HIGH, REG_CYCLES_LOW, REG_ID, REG_STATUS, REG_STEP};

/// One thing done to the registers. Each answers a word: a read what it
/// read, a wait the status that ended it, a write 0.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Access {
    Read(u32),
    Write(u32, u32),
    /// Until the register's bits under the mask are the value.
    Wait {
        address: u32,
        mask: u32,
        value: u32,
    },
}

pub trait Bus {
    /// The accesses, in order: an answer for each.
    fn batch(&mut self, accesses: &[Access]) -> Result<Vec<u32>, String>;
}

/// A batch as a line: `r A`, `w A V`, `p A M V`, hex, `;` between them.
pub fn line_of(accesses: &[Access]) -> String {
    let each: Vec<String> = accesses
        .iter()
        .map(|access| match access {
            Access::Read(address) => format!("r {address:x}"),
            Access::Write(address, value) => format!("w {address:x} {value:x}"),
            Access::Wait {
                address,
                mask,
                value,
            } => format!("p {address:x} {mask:x} {value:x}"),
        })
        .collect();
    each.join(";")
}

/// A line as a batch.
pub fn accesses_of(line: &str) -> Result<Vec<Access>, String> {
    let hex = |word: &str| {
        u32::from_str_radix(word, 16).map_err(|_| format!("`{word}` is not a hex word"))
    };
    line.split(';')
        .map(|each| {
            let words: Vec<&str> = each.split_whitespace().collect();
            match words.as_slice() {
                ["r", address] => Ok(Access::Read(hex(address)?)),
                ["w", address, value] => Ok(Access::Write(hex(address)?, hex(value)?)),
                ["p", address, mask, value] => Ok(Access::Wait {
                    address: hex(address)?,
                    mask: hex(mask)?,
                    value: hex(value)?,
                }),
                _ => Err(format!("`{}` is not r A, w A V or p A M V", each.trim())),
            }
        })
        .collect()
}

/// Serves the line protocol: a line in, a line out, the answers in hex
/// with a space between, or `e WHY`; until the input ends or `q`.
pub fn serve(
    bus: &mut dyn Bus,
    input: &mut dyn BufRead,
    output: &mut dyn Write,
) -> std::io::Result<()> {
    let mut line = String::new();
    loop {
        line.clear();
        if input.read_line(&mut line)? == 0 || line.trim() == "q" {
            return Ok(());
        }
        if line.trim().is_empty() {
            continue;
        }
        let answer = accesses_of(line.trim()).and_then(|accesses| bus.batch(&accesses));
        match answer {
            Ok(words) => {
                let words: Vec<String> = words.iter().map(|word| format!("{word:x}")).collect();
                writeln!(output, "{}", words.join(" "))?;
            }
            Err(why) => writeln!(output, "e {}", why.replace('\n', " "))?,
        }
        output.flush()?;
    }
}

/// A bus at the other end of the line protocol: a program's input and
/// output, as a child process's or an SSH session's.
pub struct LineBus<W: Write, R: BufRead> {
    pub to: W,
    pub from: R,
}

impl<W: Write, R: BufRead> Bus for LineBus<W, R> {
    fn batch(&mut self, accesses: &[Access]) -> Result<Vec<u32>, String> {
        let lost = |error: std::io::Error| format!("the FPGA's program is gone: {error}");
        writeln!(self.to, "{}", line_of(accesses)).map_err(lost)?;
        self.to.flush().map_err(lost)?;
        let mut line = String::new();
        if self.from.read_line(&mut line).map_err(lost)? == 0 {
            return Err("the FPGA's program is gone: it said nothing".to_owned());
        }
        let line = line.trim();
        if let Some(why) = line.strip_prefix("e ") {
            return Err(why.to_owned());
        }
        let words: Result<Vec<u32>, String> = line
            .split_whitespace()
            .map(|word| {
                u32::from_str_radix(word, 16)
                    .map_err(|_| format!("the FPGA's program said `{line}`"))
            })
            .collect();
        let words = words?;
        if words.len() != accesses.len() {
            return Err(format!(
                "the FPGA's program gave {} answers to {}",
                words.len(),
                accesses.len()
            ));
        }
        Ok(words)
    }
}

/// A port of the map: its name, width and first word's offset.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Place {
    pub name: String,
    pub width: u32,
    pub offset: u32,
}

impl Place {
    pub fn words(&self) -> u32 {
        self.width.div_ceil(32)
    }
}

/// What a design gave: each output's words, lowest first, and the cycles
/// it has run.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Reading {
    pub outputs: Vec<(String, Vec<u32>)>,
    pub cycles: u64,
}

/// A design behind the wrapper, driven through a bus by its map.
pub struct Device<B: Bus> {
    pub bus: B,
    pub top: String,
    pub inputs: Vec<Place>,
    pub outputs: Vec<Place>,
}

fn places(map: &Value, key: &str) -> Result<Vec<Place>, String> {
    let list = map[key]
        .as_array()
        .ok_or_else(|| format!("the map has no `{key}`"))?;
    list.iter()
        .map(|each| {
            let number = |field: &str| {
                each[field]
                    .as_u64()
                    .map(|n| n as u32)
                    .ok_or_else(|| format!("the map's `{key}` has one with no `{field}`"))
            };
            Ok(Place {
                name: each["name"]
                    .as_str()
                    .ok_or("a port of the map has no name")?
                    .to_owned(),
                width: number("width")?,
                offset: number("offset")?,
            })
        })
        .collect()
}

impl<B: Bus> Device<B> {
    /// The design of `map`, on the bus: its id read, to be sure it is one.
    pub fn new(mut bus: B, map: &Value) -> Result<Device<B>, String> {
        let id = bus.batch(&[Access::Read(REG_ID)])?[0];
        if id != ID {
            return Err(format!(
                "what is there is not a design of CReda's: its id is {id:#x}, not {ID:#x} (\"CRDA\")"
            ));
        }
        Ok(Device {
            bus,
            top: map["top"].as_str().unwrap_or("").to_owned(),
            inputs: places(map, "inputs")?,
            outputs: places(map, "outputs")?,
        })
    }

    /// In one batch: the inputs written, the design waited for, `step`
    /// cycles stepped and waited for, the outputs and cycles read. A value
    /// is the port's words, lowest first; an input not named keeps its
    /// value.
    pub fn io(&mut self, writes: &[(String, Vec<u32>)], step: u32) -> Result<Reading, String> {
        let mut accesses = Vec::new();
        for (name, words) in writes {
            let place = self
                .inputs
                .iter()
                .find(|place| &place.name == name)
                .ok_or_else(|| format!("`{}` has no input `{name}`", self.top))?;
            if words.len() as u32 > place.words() {
                return Err(format!(
                    "`{name}` is {} bits: {} words is too many",
                    place.width,
                    words.len()
                ));
            }
            for (at, word) in words.iter().enumerate() {
                accesses.push(Access::Write(place.offset + 4 * at as u32, *word));
            }
        }
        let ready = Access::Wait {
            address: REG_STATUS,
            mask: 1,
            value: 0,
        };
        accesses.push(ready);
        if step > 0 {
            accesses.push(Access::Write(REG_STEP, step));
            accesses.push(ready);
        }
        let first = accesses.len();
        for place in &self.outputs {
            for at in 0..place.words() {
                accesses.push(Access::Read(place.offset + 4 * at));
            }
        }
        accesses.push(Access::Read(REG_CYCLES_LOW));
        accesses.push(Access::Read(REG_CYCLES_HIGH));
        let answers = self.bus.batch(&accesses)?;
        let mut at = first;
        let mut outputs = Vec::new();
        for place in &self.outputs {
            let mut words: Vec<u32> = answers[at..at + place.words() as usize].to_vec();
            at += place.words() as usize;
            let spare = place.words() * 32 - place.width;
            if let Some(last) = words.last_mut() {
                *last &= u32::MAX >> spare;
            }
            outputs.push((place.name.clone(), words));
        }
        let cycles = u64::from(answers[at]) | (u64::from(answers[at + 1]) << 32);
        Ok(Reading { outputs, cycles })
    }

    /// The design's clock left running, or stopped.
    pub fn run(&mut self, running: bool) -> Result<(), String> {
        self.bus
            .batch(&[Access::Write(REG_CONTROL, u32::from(running))])
            .map(|_| ())
    }
}

/// A value of `width` bits as words, lowest first, from hex (`0x` or not)
/// or decimal (`#` first, or digits only and short).
pub fn words_of(width: u32, text: &str) -> Result<Vec<u32>, String> {
    let text = text.trim().replace('_', "");
    let digits = text.strip_prefix("0x").or_else(|| text.strip_prefix("0X"));
    let mut words = vec![0u32; width.div_ceil(32).max(1) as usize];
    match digits {
        Some(hex) => {
            if hex.is_empty() {
                return Err(format!("`{text}` has no digits"));
            }
            for (at, digit) in hex.chars().rev().enumerate() {
                let nibble = digit
                    .to_digit(16)
                    .ok_or_else(|| format!("`{text}` is not hex"))?;
                let bit = 4 * at as u32;
                if nibble != 0 && bit >= width {
                    return Err(format!("`{text}` is wider than {width} bits"));
                }
                if bit < 32 * words.len() as u32 {
                    words[(bit / 32) as usize] |= nibble << (bit % 32);
                }
            }
        }
        None => {
            let number: u64 = text
                .strip_prefix('#')
                .unwrap_or(&text)
                .parse()
                .map_err(|_| format!("`{text}` is not a number: give hex as 0x…"))?;
            if width < 64 && number >> width != 0 {
                return Err(format!("`{text}` is wider than {width} bits"));
            }
            words[0] = number as u32;
            if words.len() > 1 {
                words[1] = (number >> 32) as u32;
            } else if number >> 32 != 0 {
                return Err(format!("`{text}` is wider than {width} bits"));
            }
        }
    }
    if !width.is_multiple_of(32)
        && words[(width / 32) as usize..]
            .iter()
            .enumerate()
            .any(|(at, word)| {
                if at == 0 {
                    word >> (width % 32) != 0
                } else {
                    *word != 0
                }
            })
    {
        return Err(format!("`{text}` is wider than {width} bits"));
    }
    Ok(words)
}

/// Words as hex, `0x` first, no leading zeros.
pub fn hex_of(words: &[u32]) -> String {
    let mut text: String = words
        .iter()
        .rev()
        .map(|word| format!("{word:08x}"))
        .collect();
    let kept = text.trim_start_matches('0').len().max(1);
    text = text[text.len() - kept..].to_owned();
    format!("0x{text}")
}

/// The program CReda puts on an F2 instance: the line protocol on slot 0's
/// OCL, through AWS's own library (`libfpga_mgmt`, which `sdk_setup.sh`
/// installs); or, with `--bar FILE`, on a file of 4 KiB, to be checked
/// without an FPGA. Each line it takes marks it busy, for the instance's
/// watch on idleness.
pub const INSTANCE_PROGRAM: &str = r#"#!/usr/bin/env python3
"""CReda's program on an F2 instance: the line protocol of creda_fpga::drive
on the OCL registers of an FPGA slot. Written by CReda."""
import argparse, ctypes, mmap, os, sys, time

parser = argparse.ArgumentParser()
parser.add_argument("--slot", type=int, default=0)
parser.add_argument("--bar", help="a file standing in for the OCL BAR, to check this without an FPGA")
parser.add_argument("--timeout", type=float, default=10.0, help="seconds a wait may take")
parser.add_argument("--active", default="/run/creda-active", help="touched at each line")
options = parser.parse_args()

if options.bar:
    handle = open(options.bar, "r+b")
    bar = mmap.mmap(handle.fileno(), 4096)
    words = memoryview(bar).cast("I")
    def peek(address):
        return words[address // 4]
    def poke(address, value):
        words[address // 4] = value
else:
    lib = ctypes.CDLL("libfpga_mgmt.so.1")
    if lib.fpga_mgmt_init() != 0:
        sys.exit("creda_fpga.py: fpga_mgmt_init failed")
    pci = ctypes.c_int(-1)
    # FPGA_APP_PF = 0, APP_PF_BAR0 = 0: the OCL port.
    if lib.fpga_pci_attach(options.slot, 0, 0, 0, ctypes.byref(pci)) != 0:
        sys.exit("creda_fpga.py: cannot attach to slot %d's OCL BAR: is an AFI loaded?" % options.slot)
    lib.fpga_pci_peek.argtypes = [ctypes.c_int, ctypes.c_uint64, ctypes.POINTER(ctypes.c_uint32)]
    lib.fpga_pci_poke.argtypes = [ctypes.c_int, ctypes.c_uint64, ctypes.c_uint32]
    def peek(address):
        value = ctypes.c_uint32()
        if lib.fpga_pci_peek(pci, address, ctypes.byref(value)) != 0:
            raise IOError("peek %x failed" % address)
        return value.value
    def poke(address, value):
        if lib.fpga_pci_poke(pci, address, value) != 0:
            raise IOError("poke %x failed" % address)

def one(command):
    words = command.split()
    if len(words) == 2 and words[0] == "r":
        return peek(int(words[1], 16))
    if len(words) == 3 and words[0] == "w":
        poke(int(words[1], 16), int(words[2], 16))
        return 0
    if len(words) == 4 and words[0] == "p":
        address, mask, value = (int(word, 16) for word in words[1:])
        end = time.monotonic() + options.timeout
        while True:
            got = peek(address)
            if got & mask == value:
                return got
            if time.monotonic() > end:
                raise IOError("waited %gs for %x: it is %x" % (options.timeout, address, got))
    raise ValueError("`%s` is not r A, w A V or p A M V" % command.strip())

for line in sys.stdin:
    line = line.strip()
    if line == "q":
        break
    if not line:
        continue
    try:
        with open(options.active, "a"):
            os.utime(options.active)
    except OSError:
        pass
    try:
        answers = [one(command) for command in line.split(";")]
        print(" ".join("%x" % answer for answer in answers), flush=True)
    except Exception as error:
        print("e %s" % str(error).replace("\n", " "), flush=True)
"#;
