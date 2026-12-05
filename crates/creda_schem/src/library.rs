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
    /// Empty for one that is read where it is found and not offered.
    pub group: &'static str,
    /// Parameters and their defaults.
    pub params: Vec<(&'static str, u64)>,
    /// Its pins as they are with its parameters at their defaults.
    pub pins: Vec<Pin>,
    /// For a block with as many inputs, or outputs, as a parameter of
    /// its instance says: the parameter, and the fewest and the most it
    /// may be.
    pub many: Option<(&'static str, u64, u64)>,
    /// Drawn with a bubble on its output: it inverts.
    pub inverts: bool,
}

/// The names of the inputs of a block that has as many as it is given.
pub const LETTERS: [&str; 16] = [
    "A", "B", "C", "D", "E", "F", "G", "H", "I", "J", "K", "L", "M", "N", "O", "P",
];

/// The names of the outputs of a decoder.
pub const OUTS: [&str; 16] = [
    "Y0", "Y1", "Y2", "Y3", "Y4", "Y5", "Y6", "Y7", "Y8", "Y9", "Y10", "Y11", "Y12", "Y13", "Y14",
    "Y15",
];

/// The parameters that give the width of each input of a `join`.
pub const JOIN_WIDTHS: [&str; 8] = [
    "A_WIDTH", "B_WIDTH", "C_WIDTH", "D_WIDTH", "E_WIDTH", "F_WIDTH", "G_WIDTH", "H_WIDTH",
];

/// The operations of an `alu`, as RISC-V writes them, with the code that
/// chooses each: bit 30 of the instruction above its `funct3`. Bit `i`
/// of `OPS` keeps the `i`th of them. Those of RV32I first; then, on the
/// codes it leaves free, those of the bit manipulation extension Zbb
/// whose encodings fall on them (ROL, XNOR, ORN, ANDN), and MIN and MAX,
/// signed, on the two no encoding reaches. After the first ten, so that
/// an `OPS` written before them keeps what it kept.
pub const ALU_OPS: [(&str, u64); 16] = [
    ("ADD", 0),
    ("SLL", 1),
    ("SLT", 2),
    ("SLTU", 3),
    ("XOR", 4),
    ("SRL", 5),
    ("OR", 6),
    ("AND", 7),
    ("SUB", 8),
    ("SRA", 13),
    ("ROL", 9),
    ("MIN", 10),
    ("MAX", 11),
    ("XNOR", 12),
    ("ORN", 14),
    ("ANDN", 15),
];

/// The name of the operation an `alu` does for this code, if it does one.
pub fn alu_op_name(code: u64) -> Option<&'static str> {
    ALU_OPS
        .iter()
        .find(|(_, each)| *each == code)
        .map(|(name, _)| *name)
}

/// The gates that have as many inputs as they are given.
pub const GATES: [&str; 6] = ["and", "or", "xor", "nand", "nor", "xnor"];

impl Block {
    /// How many inputs or outputs it has with these parameters, for a
    /// block that has as many as it is told: held to what it may have.
    pub fn count(&self, params: &BTreeMap<String, u64>) -> usize {
        match self.many {
            Some((param, least, most)) => params
                .get(param)
                .copied()
                .unwrap_or(least)
                .clamp(least, most) as usize,
            None => 0,
        }
    }

    /// The pins it has with these values for its parameters. Most blocks
    /// have the pins they have. A gate, a `mux`, a `join` or an encoder
    /// has as many inputs as `INPUTS` says, a decoder as many outputs
    /// as `OUTPUTS`, and an adder has a carry in and out if `CARRY`
    /// says so.
    pub fn pins_for(&self, params: &BTreeMap<String, u64>) -> Vec<Pin> {
        let count = self.count(params);
        let letters = &LETTERS[..count.min(LETTERS.len())];
        let each =
            |width: &str| -> Vec<Pin> { letters.iter().map(|name| input(name, width)).collect() };
        match self.name {
            name if GATES.contains(&name) => {
                let mut pins = each("WIDTH");
                pins.push(output("Y", "WIDTH"));
                pins
            }
            "mux" => {
                let mut pins = each("WIDTH");
                pins.push(input("S", "clog2(INPUTS)"));
                pins.push(output("Y", "WIDTH"));
                pins
            }
            "join" => {
                // The upper bits at the top, as a bus is written; as
                // wide together as its inputs.
                let widths = &JOIN_WIDTHS[..count];
                let mut pins: Vec<Pin> = letters
                    .iter()
                    .zip(widths)
                    .map(|(name, width)| input(name, width))
                    .collect();
                pins.push(output("Y", &widths.join(" + ")));
                pins
            }
            "encoder" => {
                let mut pins = each("1");
                pins.push(output("Y", "clog2(INPUTS)"));
                pins.push(output("ANY", "1"));
                pins
            }
            "decoder" => {
                let mut pins = vec![input("A", "clog2(OUTPUTS)"), optional("EN")];
                pins.extend(OUTS[..count].iter().map(|name| output(name, "1")));
                pins
            }
            _ => self.pins.clone(),
        }
    }

    /// The parameters it has with these values: all of them, but that a
    /// `join` has a width only for each input it has.
    pub fn params_for(&self, params: &BTreeMap<String, u64>) -> Vec<(&'static str, u64)> {
        let used = self.count(params);
        let unused = |name: &str| {
            let place = JOIN_WIDTHS.iter().position(|each| *each == name);
            self.name == "join" && place.is_some_and(|place| place >= used)
        };
        let kept = self.params.iter().filter(|(name, _)| !unused(name));
        kept.copied().collect()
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

/// A name the palette offers that is a block with a parameter set: a
/// block and a number. For a gate, `nand3` is three inputs and `nand16`
/// a bus of 16 bits. For a `mux`, a `join`, an encoder or a decoder the
/// number is how many inputs or outputs it has: `mux4`. `mux2` is not
/// one: it is a block of its own, read where it is found.
pub fn preset(name: &str) -> Option<(Block, Vec<(&'static str, u64)>)> {
    let digits = name.chars().rev().take_while(char::is_ascii_digit).count();
    let (stem, number) = name.split_at(name.len() - digits);
    let number: u64 = number.parse().ok()?;
    if block(name).is_some() {
        return None;
    }
    let block = block(stem)?;
    let (param, least, most) = block.many?;
    let gate = GATES.contains(&block.name);
    match number {
        16 | 32 | 64 if gate => Some((block, vec![("WIDTH", number)])),
        _ if number > least && number <= most => Some((block, vec![(param, number)])),
        _ => None,
    }
}

/// Every preset, for the palette: its name, the block it is, and a line
/// about it.
pub fn presets() -> Vec<(String, &'static str, String)> {
    let mut list = Vec::new();
    for block in all().iter().filter(|block| block.many.is_some()) {
        let Some((param, _, _)) = block.many else {
            continue;
        };
        let what = if param == "OUTPUTS" {
            "outputs"
        } else {
            "inputs"
        };
        let counts: &[u64] = match block.name {
            name if GATES.contains(&name) => &[3, 4],
            "mux" | "decoder" | "encoder" => &[4, 8, 16],
            _ => &[3, 4],
        };
        for count in counts {
            list.push((
                format!("{}{count}", block.name),
                block.name,
                format!("{} with {count} {what}", block.name),
            ));
        }
        if GATES.contains(&block.name) {
            for width in [16, 32, 64] {
                list.push((
                    format!("{}{width}", block.name),
                    block.name,
                    format!("{} of two buses of {width} bits", block.name),
                ));
            }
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
    optional_of(name, "1")
}

fn optional_of(name: &'static str, width: &str) -> Pin {
    Pin {
        optional: true,
        ..input(name, width)
    }
}

/// The names of the values of a parameter that is a choice, from 0 up:
/// shown and set by name.
pub fn choices(param: &str) -> Option<&'static [&'static str]> {
    Some(match param {
        "SIGNED" => &["unsigned", "signed"],
        "FALLING" => &["rising edge", "falling edge"],
        "ASYNC" => &["reset on the clock", "reset at once"],
        "READ" => &["read at once", "read on the clock"],
        _ => return None,
    })
}

/// Every block the palette offers, in its order.
pub fn blocks() -> Vec<Block> {
    let offered = all().iter().filter(|block| !block.group.is_empty());
    offered.cloned().collect()
}

/// The blocks, made once.
fn all() -> &'static [Block] {
    static BLOCKS: OnceLock<Vec<Block>> = OnceLock::new();
    BLOCKS.get_or_init(make)
}

fn make() -> Vec<Block> {
    let word = || vec![("WIDTH", 1)];
    let ab = || {
        vec![
            input("A", "WIDTH"),
            input("B", "WIDTH"),
            output("Y", "WIDTH"),
        ]
    };
    // A gate of as many inputs as its instance says, two unless told.
    let gate = |name, summary, inverts| Block {
        name,
        summary,
        group: "Gates",
        params: vec![("WIDTH", 1), ("INPUTS", 2)],
        pins: ab(),
        many: Some(("INPUTS", 2, 8)),
        inverts,
    };
    let one = |name, summary, group| Block {
        name,
        summary,
        group,
        params: word(),
        pins: vec![input("A", "WIDTH"), output("Y", "WIDTH")],
        ..Block::default()
    };
    let two = |name, summary, params| Block {
        name,
        summary,
        group: "Arithmetic",
        params,
        pins: ab(),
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
    let signed = || vec![("WIDTH", 1), ("SIGNED", 0)];
    let shift = |name, summary, params| Block {
        name,
        summary,
        group: "Arithmetic",
        params,
        pins: vec![
            input("A", "WIDTH"),
            input("B", "clog2(WIDTH)"),
            output("Y", "WIDTH"),
        ],
        ..Block::default()
    };
    let mut blocks = vec![
        Block {
            name: "const",
            group: "Ports",
            summary: "a constant value",
            params: vec![("WIDTH", 1), ("VALUE", 0)],
            pins: vec![output("Y", "WIDTH")],
            ..Block::default()
        },
        Block {
            inverts: true,
            ..one("not", "inverts every bit", "Gates")
        },
        one("buf", "passes every bit on as it is", "Gates"),
        gate("and", "AND of its inputs, bit by bit", false),
        gate("or", "OR of its inputs, bit by bit", false),
        gate("xor", "XOR of its inputs, bit by bit", false),
        gate("nand", "AND of its inputs, inverted", true),
        gate("nor", "OR of its inputs, inverted", true),
        gate("xnor", "XOR of its inputs, inverted", true),
        Block {
            name: "tristate",
            summary: "A when EN is 1, and nothing when it is 0: several may drive one net",
            group: "Gates",
            params: word(),
            pins: vec![input("A", "WIDTH"), input("EN", "1"), output("Y", "WIDTH")],
            ..Block::default()
        },
        reduce("reduce_and", "1 if every bit is 1"),
        reduce("reduce_or", "1 if any bit is 1"),
        reduce("reduce_xor", "the parity: 1 if an odd number of bits are 1"),
        Block {
            pins: vec![
                input("A", "WIDTH"),
                input("B", "WIDTH"),
                optional("CIN"),
                output("Y", "WIDTH"),
                Pin {
                    optional: true,
                    ..output("COUT", "1")
                },
            ],
            ..two(
                "add",
                "A + B + CIN, with the carry out of the top as COUT; CIN is 0 when nothing is on it",
                word(),
            )
        },
        Block {
            pins: vec![
                input("A", "WIDTH"),
                input("B", "WIDTH"),
                optional("BIN"),
                output("Y", "WIDTH"),
                Pin {
                    optional: true,
                    ..output("BOUT", "1")
                },
            ],
            ..two(
                "sub",
                "A - B - BIN, with BOUT 1 when it went below zero; BIN is 0 when nothing is on it",
                word(),
            )
        },
        one("neg", "minus A: its two's complement", "Arithmetic"),
        Block {
            pins: vec![
                input("A", "WIDTH"),
                input("B", "WIDTH"),
                output("Y", "WIDTH * 2"),
            ],
            ..two(
                "mul",
                "A times B, twice as wide; SIGNED for two's complement",
                signed(),
            )
        },
        shift("shl", "A shifted left by B places", word()),
        shift(
            "shr",
            "A shifted right by B places; SIGNED keeps the sign",
            signed(),
        ),
        Block {
            name: "alu",
            group: "Arithmetic",
            summary: "the ALU of RISC-V: A and B, and OP chooses ADD, SUB, shifts, compares and logic, with ROL, MIN, MAX, XNOR, ORN and ANDN on the other codes; Y with ZERO, NEG, CARRY and OVERFLOW. CIN, 0 when nothing is on it, is added by ADD and taken away by SUB",
            params: vec![("WIDTH", 32), ("OPS", 65535)],
            pins: vec![
                input("A", "WIDTH"),
                input("B", "WIDTH"),
                input("OP", "4"),
                optional("CIN"),
                output("Y", "WIDTH"),
                output("ZERO", "1"),
                output("NEG", "1"),
                output("CARRY", "1"),
                output("OVERFLOW", "1"),
            ],
            ..Block::default()
        },
        test("eq", "1 if A equals B", word()),
        test("ne", "1 if A differs from B", word()),
        test("lt", "1 if A is less than B", signed()),
        test("le", "1 if A is less than or equal to B", signed()),
        Block {
            name: "mux",
            group: "Select",
            summary: "the input that S chooses: A for 0, B for 1 and on; 0 past the last",
            params: vec![("WIDTH", 1), ("INPUTS", 2)],
            pins: vec![
                input("A", "WIDTH"),
                input("B", "WIDTH"),
                input("S", "1"),
                output("Y", "WIDTH"),
            ],
            many: Some(("INPUTS", 2, 16)),
            ..Block::default()
        },
        Block {
            name: "decoder",
            group: "Select",
            summary: "the one output that A names is 1; none, while EN is 0",
            params: vec![("OUTPUTS", 2)],
            pins: vec![
                input("A", "1"),
                optional("EN"),
                output("Y0", "1"),
                output("Y1", "1"),
            ],
            many: Some(("OUTPUTS", 2, 16)),
            ..Block::default()
        },
        Block {
            name: "encoder",
            group: "Select",
            summary: "which input is 1, the last if several are; ANY is 1 if any is",
            params: vec![("INPUTS", 2)],
            pins: vec![
                input("A", "1"),
                input("B", "1"),
                output("Y", "1"),
                output("ANY", "1"),
            ],
            many: Some(("INPUTS", 2, 16)),
            ..Block::default()
        },
        Block {
            name: "reg",
            group: "Storage",
            summary: "a register, on the rising edge of CLK or the falling; EN and RST are optional, and RST loads RESET_VALUE on the clock or at once",
            params: vec![
                ("WIDTH", 1),
                ("RESET_VALUE", 0),
                ("FALLING", 0),
                ("ASYNC", 0),
            ],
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
            name: "latch",
            group: "Storage",
            summary: "a latch: Q follows D while EN is 1, and keeps it while EN is 0",
            params: word(),
            pins: vec![input("D", "WIDTH"), input("EN", "1"), output("Q", "WIDTH")],
            ..Block::default()
        },
        Block {
            name: "sr_latch",
            group: "Storage",
            summary: "a set-reset latch, bit by bit: S sets, R clears, and R wins",
            params: word(),
            pins: vec![
                input("S", "WIDTH"),
                input("R", "WIDTH"),
                output("Q", "WIDTH"),
            ],
            ..Block::default()
        },
        Block {
            name: "ram",
            group: "Storage",
            summary: "a memory: written on the clock while WE is 1, and read at two addresses at once or on the clock; its contents from a file",
            params: vec![("WIDTH", 8), ("ADDR_WIDTH", 4), ("READ", 0)],
            pins: vec![
                input("CLK", "1"),
                input("WE", "1"),
                input("WADDR", "ADDR_WIDTH"),
                input("WDATA", "WIDTH"),
                input("RADDR", "ADDR_WIDTH"),
                optional_of("RADDR2", "ADDR_WIDTH"),
                output("RDATA", "WIDTH"),
                output("RDATA2", "WIDTH"),
            ],
            ..Block::default()
        },
        Block {
            name: "rom",
            group: "Storage",
            summary: "a memory that is only read, at once; its contents from a file",
            params: vec![("WIDTH", 8), ("ADDR_WIDTH", 4)],
            pins: vec![input("ADDR", "ADDR_WIDTH"), output("DATA", "WIDTH")],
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
            summary: "its inputs side by side as one bus, A the upper bits",
            params: std::iter::once(("INPUTS", 2))
                .chain(JOIN_WIDTHS.iter().map(|name| (*name, 1)))
                .collect(),
            pins: vec![
                input("A", "A_WIDTH"),
                input("B", "B_WIDTH"),
                output("Y", "A_WIDTH + B_WIDTH"),
            ],
            many: Some(("INPUTS", 2, 8)),
            ..Block::default()
        },
        Block {
            name: "extend",
            group: "Bus",
            summary: "A made WIDTH bits wide, with zeros above it; SIGNED, with its sign",
            params: vec![("IN_WIDTH", 1), ("WIDTH", 2), ("SIGNED", 0)],
            pins: vec![input("A", "IN_WIDTH"), output("Y", "WIDTH")],
            ..Block::default()
        },
    ];
    // Read where it is found in a drawing kept from before there was a
    // `mux` of any number of inputs, and not offered: a `mux` of two.
    blocks.push(Block {
        name: "mux2",
        group: "",
        summary: "A when S is 0, B when S is 1",
        params: word(),
        pins: vec![
            input("A", "WIDTH"),
            input("B", "WIDTH"),
            input("S", "1"),
            output("Y", "WIDTH"),
        ],
        ..Block::default()
    });
    blocks
}

/// The block with this name.
pub fn block(name: &str) -> Option<Block> {
    all().iter().find(|block| block.name == name).cloned()
}
