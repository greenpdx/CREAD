//! The blocks of the library against Verilog, under Icarus Verilog: a
//! block drawn into a module of its own, given random inputs through a
//! session, must give what the Verilog for it gives, for every number
//! of inputs it may have and at several widths.
//!
//! These need `iverilog`, so they are ignored by a plain `cargo test`;
//! `cargo xtask blocks` and `cargo xtask ci` run them.

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::path::PathBuf;
use std::process::Command;

use creda_live::Session;
use creda_schem::expr::Expr;
use creda_schem::library::LETTERS;
use creda_schem::model::{Dir, Instance, Module, Port, Project};
use creda_sim::PowerUp;

/// A small generator of numbers, the same each run.
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    }

    /// A value of `width` bits, as hex: now and then all zeros or all
    /// ones, which is where gates are most often wrong.
    fn hex(&mut self, width: u32) -> String {
        let all = if width == 64 {
            u64::MAX
        } else {
            (1 << width) - 1
        };
        let value = match self.next() % 8 {
            0 => 0,
            1 => all,
            _ => self.next() & all,
        };
        format!("{value:x}")
    }
}

/// One thing to check: a block with its parameters, the Verilog for
/// its output in terms of inputs `a`, `b` and on, and how wide the
/// output is.
struct Case {
    of: &'static str,
    params: Vec<(&'static str, u64)>,
    inputs: usize,
    width: u32,
    verilog: String,
}

/// A module that is the one block, with a port on each of its pins.
fn module(case: &Case) -> Project {
    let mut module = Module {
        name: "one".into(),
        ..Module::default()
    };
    let port = |name: String, dir| Port {
        id: format!("p_{name}"),
        name,
        dir,
        width: Expr::Int(u64::from(case.width)),
        side: Default::default(),
    };
    let mut conn = BTreeMap::new();
    for letter in &LETTERS[..case.inputs] {
        let name = letter.to_lowercase();
        conn.insert((*letter).to_owned(), format!("p_{name}"));
        module.ports.push(port(name, Dir::In));
    }
    conn.insert("Y".to_owned(), "p_y".to_owned());
    module.ports.push(port("y".into(), Dir::Out));
    module.instances.push(Instance {
        id: "u_g".into(),
        name: "g".into(),
        of: case.of.to_owned(),
        params: case
            .params
            .iter()
            .map(|(name, value)| ((*name).to_owned(), Expr::Int(*value)))
            .collect(),
        conn,
        note: String::new(),
    });
    Project {
        name: "one".into(),
        top: "one".into(),
        modules: BTreeMap::from([("one".to_owned(), module)]),
    }
}

/// Runs a Verilog testbench under Icarus and gives what it printed.
fn icarus(name: &str, source: &str) -> String {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../target/blocks");
    std::fs::create_dir_all(&dir).unwrap();
    let (file, built) = (
        dir.join(format!("{name}.v")),
        dir.join(format!("{name}.vvp")),
    );
    std::fs::write(&file, source).unwrap();
    let compile = Command::new("iverilog")
        .args(["-g2012", "-o"])
        .arg(&built)
        .arg(&file)
        .output()
        .expect("iverilog must be installed");
    assert!(
        compile.status.success(),
        "iverilog failed on {}:\n{}",
        file.display(),
        String::from_utf8_lossy(&compile.stderr)
    );
    let run = Command::new("timeout")
        .args(["120", "vvp", "-n"])
        .arg(&built)
        .output()
        .expect("vvp must be installed");
    assert!(
        run.status.success(),
        "vvp failed or timed out on {}",
        file.display()
    );
    String::from_utf8_lossy(&run.stdout).into_owned()
}

/// Checks every case on the same random inputs here and in Verilog.
/// Returns how many values were compared.
fn check(name: &str, cases: &[Case], vectors: usize) -> usize {
    let mut rng = Rng(11);
    // The inputs of every vector of every case, and what this gives.
    let mut ours = Vec::new();
    let mut verilog = String::from("module tb;\n");
    for (number, case) in cases.iter().enumerate() {
        let width = case.width;
        let project = module(case);
        let what = format!(
            "{} {:?} of {} inputs, {width} bits",
            case.of, case.params, case.inputs
        );
        let mut session =
            Session::new(&project, PowerUp::X).unwrap_or_else(|error| panic!("{what}: {error}"));
        let letters: Vec<String> = LETTERS[..case.inputs]
            .iter()
            .map(|l| l.to_lowercase())
            .collect();
        writeln!(
            verilog,
            "  reg [{}:0] {};",
            width - 1,
            letters
                .iter()
                .map(|l| format!("{l}{number}"))
                .collect::<Vec<_>>()
                .join(", ")
        )
        .unwrap();
        let expression = letters.iter().fold(case.verilog.clone(), |text, letter| {
            text.replace(&format!("${letter}"), &format!("{letter}{number}"))
        });
        writeln!(
            verilog,
            "  wire [{}:0] y{number} = {expression};",
            width - 1
        )
        .unwrap();
        writeln!(verilog, "  initial begin\n    #{number};").unwrap();
        for _ in 0..vectors {
            let mut line = format!("{number}");
            for letter in &letters {
                let value = rng.hex(width);
                session.set_text(letter, &format!("0x{value}")).unwrap();
                writeln!(verilog, "    {letter}{number} = {width}'h{value};").unwrap();
                write!(line, " {value}").unwrap();
            }
            let y = session.value_of("y").unwrap();
            let y = y
                .to_u64()
                .unwrap_or_else(|| panic!("{what}: an output that is not known: {y}"));
            ours.push(format!("{line} = {y:x}"));
            let shown: Vec<String> = letters.iter().map(|l| format!("{l}{number}")).collect();
            writeln!(
                verilog,
                "    #1 $display(\"{number} {} = %h\", {}, y{number});",
                vec!["%h"; letters.len()].join(" "),
                shown.join(", ")
            )
            .unwrap();
        }
        verilog.push_str("  end\n");
    }
    verilog.push_str("endmodule\n");
    let said = icarus(name, &verilog);
    // Icarus pads with zeros to the width; this does not.
    let plain = |line: &str| -> String {
        let words = line
            .split(' ')
            .map(|word| match word.trim_start_matches('0') {
                "" if !word.is_empty() && word.chars().all(|c| c == '0') => "0",
                "=" => "=",
                trimmed if word.chars().all(|c| c.is_ascii_hexdigit()) => trimmed,
                _ => word,
            });
        words.collect::<Vec<_>>().join(" ")
    };
    let mut theirs: Vec<String> = said.lines().map(plain).collect();
    let mut mine: Vec<String> = ours.iter().map(|line| plain(line)).collect();
    theirs.sort();
    mine.sort();
    assert_eq!(mine.len(), cases.len() * vectors);
    for (ours, theirs) in mine.iter().zip(&theirs) {
        assert_eq!(ours, theirs, "{name}: this, and Icarus");
    }
    assert_eq!(mine.len(), theirs.len(), "{name}");
    mine.len()
}

#[test]
#[ignore = "needs iverilog; run with `cargo xtask blocks`"]
fn gates() {
    let mut cases = Vec::new();
    for (of, operator, inverted) in [
        ("and", "&", false),
        ("or", "|", false),
        ("xor", "^", false),
        ("nand", "&", true),
        ("nor", "|", true),
        ("xnor", "^", true),
    ] {
        for inputs in 2..=8usize {
            for width in [1, 3, 8, 33, 64] {
                let terms: Vec<String> = LETTERS[..inputs]
                    .iter()
                    .map(|l| format!("${}", l.to_lowercase()))
                    .collect();
                let joined = terms.join(&format!(" {operator} "));
                cases.push(Case {
                    of,
                    params: vec![("INPUTS", inputs as u64), ("WIDTH", u64::from(width))],
                    inputs,
                    width,
                    verilog: if inverted {
                        format!("~({joined})")
                    } else {
                        joined
                    },
                });
            }
        }
    }
    // A buffer and an inverter, which have one input and no number.
    for width in [1, 8, 64] {
        for (of, verilog) in [("buf", "$a"), ("not", "~$a")] {
            cases.push(Case {
                of,
                params: vec![("WIDTH", u64::from(width))],
                inputs: 1,
                width,
                verilog: verilog.to_owned(),
            });
        }
    }
    let compared = check("gates", &cases, 24);
    println!(
        "gates: {} blocks as drawn, {compared} values, the same as Verilog under Icarus",
        cases.len()
    );
    assert_eq!(cases.len(), 6 * 7 * 5 + 6);
}
