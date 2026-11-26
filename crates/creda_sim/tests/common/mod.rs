//! What the conformance and fuzz tests share: a deterministic random
//! number generator and random instances of every cell type.

#![allow(dead_code)]

use std::path::{Path, PathBuf};
use std::process::Command;

use creda_core::cell::{CellKind, Class};
use creda_core::{Bit, Value};

/// SplitMix64: small, fast, and the same on every machine.
pub struct Rng(pub u64);

impl Rng {
    pub fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    }

    /// A number in `0..bound`.
    pub fn below(&mut self, bound: u32) -> u32 {
        (self.next() % u64::from(bound)) as u32
    }

    /// A number in `low..=high`.
    pub fn range(&mut self, low: u32, high: u32) -> u32 {
        low + self.below(high - low + 1)
    }

    pub fn chance(&mut self, percent: u32) -> bool {
        self.below(100) < percent
    }

    pub fn flag(&mut self) -> u32 {
        self.below(2)
    }

    /// A signal width: mostly small, sometimes past one and two words.
    pub fn width(&mut self) -> u32 {
        match self.below(10) {
            0..=4 => self.range(1, 8),
            5..=7 => self.range(9, 40),
            _ => self.range(41, 130),
        }
    }

    pub fn known(&mut self, width: u32) -> Value {
        Value::from_bits((0..width).map(|_| {
            if self.flag() == 1 {
                Bit::One
            } else {
                Bit::Zero
            }
        }))
    }

    /// Mostly known bits with some X and Z.
    pub fn mixed(&mut self, width: u32) -> Value {
        Value::from_bits((0..width).map(|_| match self.below(20) {
            0 | 1 => Bit::X,
            2 => Bit::Z,
            n if n % 2 == 0 => Bit::One,
            _ => Bit::Zero,
        }))
    }

    /// A value worth testing: often a corner, often fully known.
    pub fn value(&mut self, width: u32) -> Value {
        match self.below(20) {
            0 => Value::zeros(width),
            1 => Value::filled(width, Bit::One),
            2 => Value::from_u64(width, 1),
            3 => {
                let mut value = Value::zeros(width);
                value.set_bit(width - 1, Bit::One);
                value
            }
            4 => {
                let mut value = Value::filled(width, Bit::One);
                value.set_bit(width - 1, Bit::Zero);
                value
            }
            5 => Value::filled(width, Bit::X),
            6..=9 => self.mixed(width),
            _ => self.known(width),
        }
    }

    /// A small known number, such as a sensible shift amount.
    pub fn small(&mut self, width: u32, bound: u32) -> Value {
        Value::from_u64(width, self.below(bound.max(1)).into())
    }
}

/// A parameter as both the kernel and the Verilog instance take it.
#[derive(Clone)]
pub enum P {
    Number(u32),
    Bits(Value),
}

/// One instance of a cell: parameters and port widths.
pub struct Case {
    pub params: Vec<(&'static str, P)>,
    pub inputs: Vec<(&'static str, u32)>,
    pub output: (&'static str, u32),
}

impl Case {
    pub fn param(&self, name: &str) -> u32 {
        match self.params.iter().find(|(param, _)| *param == name) {
            Some((_, P::Number(number))) => *number,
            _ => panic!("no numeric parameter {name}"),
        }
    }
}

pub fn number(name: &'static str, value: u32) -> (&'static str, P) {
    (name, P::Number(value))
}

pub fn bits(name: &'static str, value: Value) -> (&'static str, P) {
    (name, P::Bits(value))
}

pub fn shape(kind: CellKind, r: &mut Rng) -> Case {
    use CellKind as K;
    match kind {
        K::Not
        | K::Pos
        | K::Neg
        | K::ReduceAnd
        | K::ReduceOr
        | K::ReduceXor
        | K::ReduceXnor
        | K::ReduceBool
        | K::LogicNot => {
            let (a, y) = (r.width(), r.width());
            Case {
                params: vec![
                    number("A_SIGNED", r.flag()),
                    number("A_WIDTH", a),
                    number("Y_WIDTH", y),
                ],
                inputs: vec![("A", a)],
                output: ("Y", y),
            }
        }
        K::Buf => {
            let width = r.width();
            Case {
                params: vec![number("WIDTH", width)],
                inputs: vec![("A", width)],
                output: ("Y", width),
            }
        }
        K::Slice => {
            let (a, y) = (r.width(), r.width());
            Case {
                params: vec![
                    number("OFFSET", r.below(a + 4)),
                    number("A_WIDTH", a),
                    number("Y_WIDTH", y),
                ],
                inputs: vec![("A", a)],
                output: ("Y", y),
            }
        }
        K::Concat => {
            let (a, b) = (r.width(), r.width());
            Case {
                params: vec![number("A_WIDTH", a), number("B_WIDTH", b)],
                inputs: vec![("A", a), ("B", b)],
                output: ("Y", a + b),
            }
        }
        K::Mux => {
            let width = r.width();
            Case {
                params: vec![number("WIDTH", width)],
                inputs: vec![("A", width), ("B", width), ("S", 1)],
                output: ("Y", width),
            }
        }
        K::Pmux => {
            let (width, selects) = (r.range(1, 40), r.range(1, 6));
            Case {
                params: vec![number("WIDTH", width), number("S_WIDTH", selects)],
                inputs: vec![("A", width), ("B", width * selects), ("S", selects)],
                output: ("Y", width),
            }
        }
        K::Bmux | K::Demux => {
            let (width, selects) = (r.range(1, 12), r.range(1, 4));
            let (narrow, wide) = (width, width << selects);
            let (a, y) = if kind == K::Bmux {
                (wide, narrow)
            } else {
                (narrow, wide)
            };
            Case {
                params: vec![number("WIDTH", width), number("S_WIDTH", selects)],
                inputs: vec![("A", a), ("S", selects)],
                output: ("Y", y),
            }
        }
        K::Tribuf => {
            let width = r.width();
            Case {
                params: vec![number("WIDTH", width)],
                inputs: vec![("A", width), ("EN", 1)],
                output: ("Y", width),
            }
        }

        K::Dff
        | K::Dffe
        | K::Adff
        | K::Adffe
        | K::Aldff
        | K::Aldffe
        | K::Sdff
        | K::Sdffe
        | K::Sdffce
        | K::Dffsr
        | K::Dffsre
        | K::Sr
        | K::Dlatch
        | K::Adlatch
        | K::Dlatchsr => {
            let widest = if r.chance(15) { 70 } else { 12 };
            let width = r.range(1, widest);
            let mut params = vec![number("WIDTH", width)];
            let mut inputs = Vec::new();
            if kind.class() == Class::Flop {
                params.push(number("CLK_POLARITY", r.flag()));
                inputs.push(("CLK", 1));
            }
            if matches!(
                kind,
                K::Dffe
                    | K::Adffe
                    | K::Aldffe
                    | K::Sdffe
                    | K::Sdffce
                    | K::Dffsre
                    | K::Dlatch
                    | K::Adlatch
                    | K::Dlatchsr
            ) {
                params.push(number("EN_POLARITY", r.flag()));
                inputs.push(("EN", 1));
            }
            if matches!(kind, K::Adff | K::Adffe | K::Adlatch) {
                params.push(number("ARST_POLARITY", r.flag()));
                params.push(bits("ARST_VALUE", r.value(width)));
                inputs.push(("ARST", 1));
            }
            if matches!(kind, K::Sdff | K::Sdffe | K::Sdffce) {
                params.push(number("SRST_POLARITY", r.flag()));
                params.push(bits("SRST_VALUE", r.value(width)));
                inputs.push(("SRST", 1));
            }
            if matches!(kind, K::Aldff | K::Aldffe) {
                params.push(number("ALOAD_POLARITY", r.flag()));
                inputs.extend([("ALOAD", 1), ("AD", width)]);
            }
            if matches!(kind, K::Dffsr | K::Dffsre | K::Sr | K::Dlatchsr) {
                params.push(number("SET_POLARITY", r.flag()));
                params.push(number("CLR_POLARITY", r.flag()));
                inputs.extend([("SET", width), ("CLR", width)]);
            }
            if kind != K::Sr {
                inputs.push(("D", width));
            }
            Case {
                params,
                inputs,
                output: ("Q", width),
            }
        }

        K::MemV2 => {
            let size = r.range(1, 12);
            // Sometimes more address bits than needed, to go out of range.
            let abits = (32 - (size - 1).leading_zeros()).max(1) + r.below(2);
            let width = r.range(1, 10);
            let (rd, wr) = (r.range(1, 3), r.range(1, 2));
            let init = if r.chance(30) {
                Value::filled(size * width, Bit::X)
            } else {
                r.mixed(size * width)
            };
            Case {
                params: vec![
                    number("SIZE", size),
                    number("OFFSET", if r.chance(30) { r.range(1, 3) } else { 0 }),
                    number("ABITS", abits),
                    number("WIDTH", width),
                    bits("INIT", init),
                    number("RD_PORTS", rd),
                    bits("RD_CLK_ENABLE", r.known(rd)),
                    bits("RD_CLK_POLARITY", r.known(rd)),
                    bits("RD_TRANSPARENCY_MASK", r.known(rd * wr)),
                    bits(
                        "RD_COLLISION_X_MASK",
                        if r.chance(25) {
                            r.known(rd * wr)
                        } else {
                            Value::zeros(rd * wr)
                        },
                    ),
                    bits("RD_WIDE_CONTINUATION", Value::zeros(rd)),
                    bits("RD_CE_OVER_SRST", r.known(rd)),
                    bits("RD_ARST_VALUE", r.mixed(rd * width)),
                    bits("RD_SRST_VALUE", r.mixed(rd * width)),
                    bits("RD_INIT_VALUE", r.mixed(rd * width)),
                    number("WR_PORTS", wr),
                    bits("WR_CLK_ENABLE", r.known(wr)),
                    bits("WR_CLK_POLARITY", r.known(wr)),
                    bits("WR_PRIORITY_MASK", Value::zeros(wr * wr)),
                    bits("WR_WIDE_CONTINUATION", Value::zeros(wr)),
                ],
                inputs: vec![
                    ("RD_CLK", rd),
                    ("RD_EN", rd),
                    ("RD_ARST", rd),
                    ("RD_SRST", rd),
                    ("RD_ADDR", rd * abits),
                    ("WR_CLK", wr),
                    ("WR_EN", wr * width),
                    ("WR_ADDR", wr * abits),
                    ("WR_DATA", wr * width),
                ],
                output: ("RD_DATA", rd * width),
            }
        }

        K::Join | K::Resolve => unreachable!("not Yosys cells; see the unit tests"),

        // Every remaining cell is a two input operator.
        _ => {
            let (mut a, mut b, mut y) = (r.width(), r.width(), r.width());
            match kind {
                // Keep exponents small enough to compute.
                K::Pow => (a, b, y) = (a.min(40), r.range(1, 6), y.min(70)),
                // Icarus Verilog returns 0 for an unsigned division wider
                // than 64 bits whose dividend has its top bit set. The wide
                // path is tested against native arithmetic instead.
                K::Div | K::Mod | K::DivFloor | K::ModFloor => {
                    (a, b, y) = (a.min(64), b.min(64), y.min(64));
                }
                K::Shl | K::Shr | K::Sshl | K::Sshr | K::Shift | K::Shiftx => b = r.range(1, 10),
                _ => {}
            }
            Case {
                params: vec![
                    number("A_SIGNED", r.flag()),
                    number("B_SIGNED", r.flag()),
                    number("A_WIDTH", a),
                    number("B_WIDTH", b),
                    number("Y_WIDTH", y),
                ],
                inputs: vec![("A", a), ("B", b)],
                output: ("Y", y),
            }
        }
    }
}

/// Yosys's Verilog models of its cells.
pub fn simlib() -> PathBuf {
    let datdir = Command::new("yosys-config")
        .arg("--datdir")
        .output()
        .ok()
        .filter(|output| output.status.success())
        .map(|output| String::from_utf8_lossy(&output.stdout).trim().to_owned())
        .unwrap_or_else(|| "/usr/share/yosys".into());
    Path::new(&datdir).join("simlib.v")
}
