//! The starter library: the blocks a schematic is drawn from.
//!
//! Each is a thin layer over cells the simulator already has; `lower.rs`
//! says which. This is enough to draw a counter or a small ALU. The full
//! library is a later phase.

use std::collections::BTreeMap;
use std::sync::OnceLock;

use crate::expr::Expr;
use crate::model::Dir;

#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Pin {
    pub name: &'static str,
    pub dir: Dir,
    /// In terms of the block's parameters.
    pub width: Expr,
    /// An input that may be left unconnected, and what that means is the
    /// block's to say.
    pub optional: bool,
}

#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct Block {
    pub name: &'static str,
    /// One line for the palette.
    pub summary: &'static str,
    /// Where it is in the palette: `Gates`, `Arithmetic` and so on.
    pub group: &'static str,
    /// Parameters and their defaults.
    pub params: Vec<(&'static str, u64)>,
    /// Its pins as they are with its parameters at their defaults.
    pub pins: Vec<Pin>,
    /// For a block with as many inputs as its `INPUTS` says, `A`, `B`
    /// and on: the fewest and the most it may have.
    pub many: Option<(u64, u64)>,
    /// Drawn with a bubble on its output: it inverts.
    pub inverts: bool,
}

/// The names of the inputs of a block that has as many as it is given.
pub const LETTERS: [&str; 8] = ["A", "B", "C", "D", "E", "F", "G", "H"];

impl Block {
    /// The pins it has with these values for its parameters. Most blocks
    /// have the pins they have; a gate has as many inputs as `INPUTS`
    /// says, held to what it may have.
    pub fn pins_for(&self, params: &BTreeMap<String, u64>) -> Vec<Pin> {
        let Some((least, most)) = self.many else {
            return self.pins.clone();
        };
        let asked = params.get("INPUTS").copied().unwrap_or(least);
        let count = asked.clamp(least, most) as usize;
        let mut pins: Vec<Pin> = LETTERS[..count]
            .iter()
            .map(|name| input(name, "WIDTH"))
            .collect();
        pins.extend(self.pins.iter().filter(|pin| pin.dir != Dir::In).cloned());
        pins
    }

    /// The values of the parameters an instance gives that are plain
    /// numbers, over the defaults: what its pins follow from.
    pub fn numbers(&self, given: &BTreeMap<String, Expr>) -> BTreeMap<String, u64> {
        let mut values = BTreeMap::new();
        for (name, default) in &self.params {
            let value = match given.get(*name) {
                Some(Expr::Int(value)) => *value,
                _ => *default,
            };
            values.insert((*name).to_owned(), value);
        }
        values
    }
}

/// A name the palette offers that is a block with parameters set: a
/// gate and a number, as `nand3` for three inputs, or `nand16` for a
/// bus of 16 bits. Gives the block and what to set.
pub fn preset(name: &str) -> Option<(Block, Vec<(&'static str, u64)>)> {
    let digits = name.chars().rev().take_while(char::is_ascii_digit).count();
    let (stem, number) = name.split_at(name.len() - digits);
    let number: u64 = number.parse().ok()?;
    let block = block(stem).filter(|block| block.many.is_some())?;
    let (_, most) = block.many?;
    match number {
        3..=8 if number <= most => Some((block, vec![("INPUTS", number)])),
        16 | 32 | 64 => Some((block, vec![("WIDTH", number)])),
        _ => None,
    }
}

/// Every preset, for the palette: its name, the block it is, and a line
/// about it.
pub fn presets() -> Vec<(String, &'static str, String)> {
    let mut list = Vec::new();
    for block in all().iter().filter(|block| block.many.is_some()) {
        for inputs in [3, 4] {
            list.push((
                format!("{}{inputs}", block.name),
                block.name,
                format!("{} with {inputs} inputs", block.name),
            ));
        }
        for width in [16, 32, 64] {
            list.push((
                format!("{}{width}", block.name),
                block.name,
                format!("{} of two buses of {width} bits", block.name),
            ));
        }
    }
    list
}

fn pin(name: &'static str, dir: Dir, width: &str) -> Pin {
    let width = Expr::parse(width).expect("library widths are written correctly");
    Pin {
        name,
        dir,
        width,
        optional: false,
    }
}

fn input(name: &'static str, width: &str) -> Pin {
    pin(name, Dir::In, width)
}

fn output(name: &'static str, width: &str) -> Pin {
    pin(name, Dir::Out, width)
}

fn optional(name: &'static str) -> Pin {
    Pin {
        optional: true,
        ..input(name, "1")
    }
}

/// Every block, in palette order.
pub fn blocks() -> Vec<Block> {
    all().to_vec()
}

/// The blocks, made once.
fn all() -> &'static [Block] {
    static BLOCKS: OnceLock<Vec<Block>> = OnceLock::new();
    BLOCKS.get_or_init(make)
}

fn make() -> Vec<Block> {
    let word = || vec![("WIDTH", 1)];
    // A gate of as many inputs as its instance says, two unless told.
    let gate = |name, summary, inverts| Block {
        name,
        summary,
        group: "Gates",
        params: vec![("WIDTH", 1), ("INPUTS", 2)],
        pins: vec![
            input("A", "WIDTH"),
            input("B", "WIDTH"),
            output("Y", "WIDTH"),
        ],
        many: Some((2, LETTERS.len() as u64)),
        inverts,
    };
    let two = |name, summary| Block {
        name,
        summary,
        group: "Arithmetic",
        params: word(),
        pins: vec![
            input("A", "WIDTH"),
            input("B", "WIDTH"),
            output("Y", "WIDTH"),
        ],
        ..Block::default()
    };
    let test = |name, summary, params| Block {
        name,
        summary,
        group: "Compare",
        params,
        pins: vec![input("A", "WIDTH"), input("B", "WIDTH"), output("Y", "1")],
        ..Block::default()
    };
    let reduce = |name, summary| Block {
        name,
        summary,
        group: "Reduce",
        params: word(),
        pins: vec![input("A", "WIDTH"), output("Y", "1")],
        ..Block::default()
    };
    vec![
        Block {
            name: "const",
            group: "Ports",
            summary: "a constant value",
            params: vec![("WIDTH", 1), ("VALUE", 0)],
            pins: vec![output("Y", "WIDTH")],
            ..Block::default()
        },
        Block {
            name: "not",
            group: "Gates",
            inverts: true,
            summary: "inverts every bit",
            params: word(),
            pins: vec![input("A", "WIDTH"), output("Y", "WIDTH")],
            ..Block::default()
        },
        Block {
            name: "buf",
            summary: "passes every bit on as it is",
            group: "Gates",
            params: word(),
            pins: vec![input("A", "WIDTH"), output("Y", "WIDTH")],
            ..Block::default()
        },
        gate("and", "AND of its inputs, bit by bit", false),
        gate("or", "OR of its inputs, bit by bit", false),
        gate("xor", "XOR of its inputs, bit by bit", false),
        gate("nand", "AND of its inputs, inverted", true),
        gate("nor", "OR of its inputs, inverted", true),
        gate("xnor", "XOR of its inputs, inverted", true),
        reduce("reduce_and", "1 if every bit is 1"),
        reduce("reduce_or", "1 if any bit is 1"),
        two("add", "A + B"),
        two("sub", "A - B"),
        test("eq", "1 if A equals B", word()),
        test(
            "lt",
            "1 if A is less than B",
            vec![("WIDTH", 1), ("SIGNED", 0)],
        ),
        Block {
            name: "mux2",
            group: "Select",
            summary: "A when S is 0, B when S is 1",
            params: word(),
            pins: vec![
                input("A", "WIDTH"),
                input("B", "WIDTH"),
                input("S", "1"),
                output("Y", "WIDTH"),
            ],
            ..Block::default()
        },
        Block {
            name: "reg",
            group: "Storage",
            summary: "a register; EN and RST are optional, and RST loads RESET_VALUE on the clock",
            params: vec![("WIDTH", 1), ("RESET_VALUE", 0)],
            pins: vec![
                input("CLK", "1"),
                input("D", "WIDTH"),
                optional("EN"),
                optional("RST"),
                output("Q", "WIDTH"),
            ],
            ..Block::default()
        },
        Block {
            name: "slice",
            group: "Bus",
            summary: "a tap: WIDTH bits of A, starting at bit OFFSET",
            params: vec![("IN_WIDTH", 1), ("OFFSET", 0), ("WIDTH", 1)],
            pins: vec![input("A", "IN_WIDTH"), output("Y", "WIDTH")],
            ..Block::default()
        },
        Block {
            name: "join",
            group: "Bus",
            summary: "HIGH and LOW side by side as one bus, HIGH the upper bits",
            params: vec![("LOW_WIDTH", 1), ("HIGH_WIDTH", 1)],
            // The upper bits at the top, as a bus is written.
            pins: vec![
                input("HIGH", "HIGH_WIDTH"),
                input("LOW", "LOW_WIDTH"),
                output("Y", "LOW_WIDTH + HIGH_WIDTH"),
            ],
            ..Block::default()
        },
    ]
}

/// The block with this name.
pub fn block(name: &str) -> Option<Block> {
    all().iter().find(|block| block.name == name).cloned()
}
