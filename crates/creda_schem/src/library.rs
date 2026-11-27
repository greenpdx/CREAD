//! The starter library: the blocks a schematic is drawn from.
//!
//! Each is a thin layer over cells the simulator already has; `lower.rs`
//! says which. This is enough to draw a counter or a small ALU. The full
//! library is a later phase.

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

#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Block {
    pub name: &'static str,
    /// One line for the palette.
    pub summary: &'static str,
    /// Parameters and their defaults.
    pub params: Vec<(&'static str, u64)>,
    pub pins: Vec<Pin>,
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
    let gate = |name, summary| Block {
        name,
        summary,
        params: word(),
        pins: vec![
            input("A", "WIDTH"),
            input("B", "WIDTH"),
            output("Y", "WIDTH"),
        ],
    };
    let test = |name, summary, params| Block {
        name,
        summary,
        params,
        pins: vec![input("A", "WIDTH"), input("B", "WIDTH"), output("Y", "1")],
    };
    let reduce = |name, summary| Block {
        name,
        summary,
        params: word(),
        pins: vec![input("A", "WIDTH"), output("Y", "1")],
    };
    vec![
        Block {
            name: "const",
            summary: "a constant value",
            params: vec![("WIDTH", 1), ("VALUE", 0)],
            pins: vec![output("Y", "WIDTH")],
        },
        Block {
            name: "not",
            summary: "inverts every bit",
            params: word(),
            pins: vec![input("A", "WIDTH"), output("Y", "WIDTH")],
        },
        gate("and", "AND of each pair of bits"),
        gate("or", "OR of each pair of bits"),
        gate("xor", "XOR of each pair of bits"),
        reduce("reduce_and", "1 if every bit is 1"),
        reduce("reduce_or", "1 if any bit is 1"),
        gate("add", "A + B"),
        gate("sub", "A - B"),
        test("eq", "1 if A equals B", word()),
        test(
            "lt",
            "1 if A is less than B",
            vec![("WIDTH", 1), ("SIGNED", 0)],
        ),
        Block {
            name: "mux2",
            summary: "A when S is 0, B when S is 1",
            params: word(),
            pins: vec![
                input("A", "WIDTH"),
                input("B", "WIDTH"),
                input("S", "1"),
                output("Y", "WIDTH"),
            ],
        },
        Block {
            name: "reg",
            summary: "a register; EN and RST are optional, and RST loads RESET_VALUE on the clock",
            params: vec![("WIDTH", 1), ("RESET_VALUE", 0)],
            pins: vec![
                input("CLK", "1"),
                input("D", "WIDTH"),
                optional("EN"),
                optional("RST"),
                output("Q", "WIDTH"),
            ],
        },
        Block {
            name: "slice",
            summary: "a tap: WIDTH bits of A, starting at bit OFFSET",
            params: vec![("IN_WIDTH", 1), ("OFFSET", 0), ("WIDTH", 1)],
            pins: vec![input("A", "IN_WIDTH"), output("Y", "WIDTH")],
        },
        Block {
            name: "join",
            summary: "HIGH and LOW side by side as one bus, HIGH the upper bits",
            params: vec![("LOW_WIDTH", 1), ("HIGH_WIDTH", 1)],
            // The upper bits at the top, as a bus is written.
            pins: vec![
                input("HIGH", "HIGH_WIDTH"),
                input("LOW", "LOW_WIDTH"),
                output("Y", "LOW_WIDTH + HIGH_WIDTH"),
            ],
        },
    ]
}

/// The block with this name.
pub fn block(name: &str) -> Option<Block> {
    all().iter().find(|block| block.name == name).cloned()
}
