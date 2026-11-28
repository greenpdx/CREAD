//! The conditions and values of state machines, worked out as CReda
//! does and as Verilog does under Icarus: every operator alone, at
//! several widths, then expressions made at random, on inputs made at
//! random. Run with `cargo xtask blocks`.

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::path::PathBuf;
use std::process::Command;

use creda_schem::cond::{Cond, parse};

/// SplitMix64: the same numbers every run.
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    }

    fn below(&mut self, n: u64) -> u64 {
        self.next() % n
    }
}

/// The inputs, of widths from one bit to forty.
const INPUTS: [(&str, u32); 6] = [("a", 1), ("b", 3), ("c", 4), ("d", 8), ("e", 13), ("f", 40)];

const BINARY: [&str; 15] = [
    "|", "^", "&", "||", "&&", "==", "!=", "<", "<=", ">", ">=", "<<", ">>", "+", "-",
];

/// An operand at random: an input, some of its bits, or a number.
fn leaf(rng: &mut Rng) -> String {
    let (name, width) = INPUTS[rng.below(INPUTS.len() as u64) as usize];
    match rng.below(5) {
        0 => {
            let value = rng.next() >> rng.below(64);
            match rng.below(3) {
                0 => format!("0x{value:x}"),
                1 => format!("0b{:b}", value & 0xff),
                _ => value.to_string(),
            }
        }
        1 if width > 1 => {
            let high = rng.below(u64::from(width)) as u32;
            let low = rng.below(u64::from(high) + 1) as u32;
            match high == low {
                true => format!("{name}[{high}]"),
                false => format!("{name}[{high}:{low}]"),
            }
        }
        _ => name.to_owned(),
    }
}

/// An expression at random, `depth` operators deep at most, in brackets
/// where it is an operand, so the text says what is meant.
fn expression(rng: &mut Rng, depth: u32) -> String {
    if depth == 0 || rng.below(4) == 0 {
        return leaf(rng);
    }
    match rng.below(5) {
        0 => {
            let op = ["!", "~", "-"][rng.below(3) as usize];
            format!("{op}({})", expression(rng, depth - 1))
        }
        _ => {
            let op = BINARY[rng.below(BINARY.len() as u64) as usize];
            // A shift by a small amount mostly, so that something is
            // left to see.
            let right = match op {
                "<<" | ">>" if rng.below(3) > 0 => rng.below(12).to_string(),
                _ => expression(rng, depth - 1),
            };
            format!("({}) {op} ({right})", expression(rng, depth - 1))
        }
    }
}

fn iverilog() -> bool {
    Command::new("iverilog").arg("-V").output().is_ok()
}

/// Works the expressions out under Icarus on each set of inputs: for
/// each set, each expression's value, as Icarus wrote it.
fn icarus(
    name: &str,
    expressions: &[Cond],
    widths: &BTreeMap<String, u32>,
    sets: &[BTreeMap<String, u64>],
) -> Vec<Vec<String>> {
    let mut v = String::from("module tb;\n");
    for (name, width) in INPUTS {
        writeln!(v, "  reg [{}:0] {name};", width - 1).unwrap();
    }
    for (index, cond) in expressions.iter().enumerate() {
        let width = cond.width(widths).unwrap();
        writeln!(v, "  wire [{}:0] y{index} = {};", width - 1, cond.verilog()).unwrap();
    }
    v.push_str("  initial begin\n");
    for set in sets {
        for (name, width) in INPUTS {
            writeln!(v, "    {name} = {width}'d{};", set[name]).unwrap();
        }
        v.push_str("    #1;\n");
        for index in 0..expressions.len() {
            writeln!(v, "    $display(\"%h\", y{index});").unwrap();
        }
    }
    v.push_str("  end\nendmodule\n");

    // A folder of its own: the tests run at once.
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!("conditions_{name}"));
    std::fs::create_dir_all(&dir).unwrap();
    let source = dir.join("tb.v");
    std::fs::write(&source, &v).unwrap();
    let compiled = dir.join("tb.vvp");
    let built = Command::new("iverilog")
        .args(["-g2012", "-o"])
        .arg(&compiled)
        .arg(&source)
        .output()
        .unwrap();
    assert!(
        built.status.success(),
        "{}",
        String::from_utf8_lossy(&built.stderr)
    );
    let run = Command::new("vvp")
        .arg("-n")
        .arg(&compiled)
        .output()
        .unwrap();
    assert!(
        run.status.success(),
        "{}",
        String::from_utf8_lossy(&run.stderr)
    );
    let lines: Vec<String> = String::from_utf8_lossy(&run.stdout)
        .lines()
        .map(str::to_owned)
        .collect();
    lines
        .chunks(expressions.len())
        .map(<[String]>::to_vec)
        .collect()
}

/// Each text read, worked out by CReda and by Icarus on `count` sets of
/// inputs, and the same. Returns how many values were compared.
fn compare(name: &str, texts: &[String], count: usize, rng: &mut Rng) -> usize {
    let widths: BTreeMap<String, u32> = INPUTS
        .iter()
        .map(|(name, width)| ((*name).to_owned(), *width))
        .collect();
    let expressions: Vec<Cond> = texts
        .iter()
        .map(|text| parse(text).unwrap_or_else(|error| panic!("{text}: {error}")))
        .collect();
    for (text, cond) in texts.iter().zip(&expressions) {
        assert!(cond.width(&widths).is_ok(), "{text}");
    }
    let sets: Vec<BTreeMap<String, u64>> = (0..count)
        .map(|_| {
            INPUTS
                .iter()
                .map(|(name, width)| {
                    // Now and then 0, all ones, or the top bit alone.
                    let mask = (1u64 << width) - 1;
                    let value = match rng.below(6) {
                        0 => 0,
                        1 => mask,
                        2 => 1 << (width - 1),
                        _ => rng.next() & mask,
                    };
                    ((*name).to_owned(), value)
                })
                .collect()
        })
        .collect();
    let seen = icarus(name, &expressions, &widths, &sets);
    assert_eq!(seen.len(), sets.len());
    let mut compared = 0;
    for (set, values) in sets.iter().zip(&seen) {
        for ((text, cond), shown) in texts.iter().zip(&expressions).zip(values) {
            let ours = cond.eval(&widths, set);
            let theirs = u64::from_str_radix(shown, 16)
                .unwrap_or_else(|_| panic!("{text}: Icarus has {shown} on {set:?}"));
            assert_eq!(
                ours,
                theirs,
                "`{text}` on {set:?}: Verilog is {}",
                cond.verilog()
            );
            compared += 1;
        }
    }
    compared
}

#[test]
#[ignore = "needs iverilog; run with `cargo xtask blocks`"]
fn every_operator_alone_is_as_verilog_has_it() {
    assert!(iverilog(), "iverilog is not installed");
    let mut rng = Rng(11);
    let mut texts = Vec::new();
    // Each binary operator between inputs of each pair of widths, and
    // with a number on either side; each unary one on each input.
    for op in BINARY {
        for (left, _) in INPUTS {
            for (right, _) in INPUTS {
                texts.push(format!("{left} {op} {right}"));
            }
            texts.push(format!("{left} {op} 5"));
            texts.push(format!("200 {op} {left}"));
        }
    }
    for op in ["!", "~", "-"] {
        for (name, _) in INPUTS {
            texts.push(format!("{op}{name}"));
            texts.push(format!("{op}{name}[0]"));
        }
    }
    let compared = compare("alone", &texts, 40, &mut rng);
    println!(
        "conditions: {} expressions of one operator, {compared} values, the same as Verilog under Icarus",
        texts.len()
    );
}

#[test]
#[ignore = "needs iverilog; run with `cargo xtask blocks`"]
fn expressions_made_at_random_are_as_verilog_has_them() {
    assert!(iverilog(), "iverilog is not installed");
    let mut rng = Rng(29);
    let texts: Vec<String> = (0..400).map(|_| expression(&mut rng, 4)).collect();
    let compared = compare("random", &texts, 30, &mut rng);
    println!(
        "conditions: {} expressions made at random, {compared} values, the same as Verilog under Icarus",
        texts.len()
    );
}
