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
use creda_schem::library::{LETTERS, OUTS};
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

    /// A value of `width` bits, as hex of the digits that takes: now
    /// and then all zeros, all ones or just the top bit, which is where
    /// blocks are most often wrong.
    fn hex(&mut self, width: u32) -> String {
        let all = if width == 64 {
            u64::MAX
        } else {
            (1 << width) - 1
        };
        let value = match self.next() % 10 {
            0 => 0,
            1 => all,
            2 => 1 << (width - 1),
            _ => self.next() & all,
        };
        format!("{value:0digits$x}", digits = width.div_ceil(4) as usize)
    }
}

/// One thing to check: a block with its parameters, the pins it has
/// with their widths, and the Verilog for its outputs in terms of its
/// inputs, each by its pin's name in lower case.
struct Case {
    of: &'static str,
    params: Vec<(&'static str, u64)>,
    ins: Vec<(&'static str, u32)>,
    outs: Vec<(&'static str, u32)>,
    verilog: String,
    /// The contents of a memory, as the text of its file.
    memory: Option<String>,
}

impl Case {
    fn new(
        of: &'static str,
        params: &[(&'static str, u64)],
        ins: &[(&'static str, u32)],
        outs: &[(&'static str, u32)],
        verilog: impl Into<String>,
    ) -> Case {
        Case {
            of,
            params: params.to_vec(),
            ins: ins.to_vec(),
            outs: outs.to_vec(),
            verilog: verilog.into(),
            memory: None,
        }
    }

    fn what(&self) -> String {
        format!("{} {:?}", self.of, self.params)
    }
}

/// A module that is the one block, with a port on each of its pins.
fn module(case: &Case) -> Project {
    let mut module = Module {
        name: "one".into(),
        ..Module::default()
    };
    let mut conn = BTreeMap::new();
    let pins = case.ins.iter().map(|pin| (pin, Dir::In));
    for ((pin, width), dir) in pins.chain(case.outs.iter().map(|pin| (pin, Dir::Out))) {
        let name = pin.to_lowercase();
        conn.insert((*pin).to_owned(), format!("p_{name}"));
        module.ports.push(Port {
            id: format!("p_{name}"),
            name,
            dir,
            width: Expr::Int(u64::from(*width)),
            side: Default::default(),
            show: Default::default(),
            note: String::new(),
            start: None,
        });
    }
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
    if let Some(text) = &case.memory {
        module.memories.insert("u_g".into(), text.clone());
    }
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

/// The Verilog of a case: written by hand, or by CReda from the block
/// drawn (`creda_schem::hdl`), its memory's file where it says.
fn verilog_of(
    name: &str,
    number: usize,
    case: &Case,
    project: &Project,
    ports: &[String],
    written: bool,
    blocks: &mut BTreeMap<String, String>,
) -> String {
    if !written {
        return format!(
            "module c{number}({});\n{}\nendmodule\n",
            ports.join(", "),
            case.verilog
        );
    }
    let text = creda_schem::hdl::write_module(project, "one")
        .unwrap_or_else(|error| panic!("{}: {error}", case.what()));
    let mut text = text.replacen("module one ", &format!("module c{number} "), 1);
    // The modules of its blocks, each once among all the cases; one of the
    // same name and other contents (a memory's) by a name of its own.
    for (block, body) in creda_schem::hdl::block_modules(project, "one")
        .unwrap_or_else(|error| panic!("{}: {error}", case.what()))
    {
        match blocks.get(&block) {
            None => {
                blocks.insert(block, body);
            }
            Some(same) if *same == body => {}
            Some(_) => {
                let renamed = format!("{block}_c{number}");
                text = text.replace(&format!("{block} "), &format!("{renamed} "));
                let body = body.replacen(
                    &format!("module {block} "),
                    &format!("module {renamed} "),
                    1,
                );
                blocks.insert(renamed, body);
            }
        }
    }
    match &case.memory {
        Some(contents) => {
            let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../target/blocks");
            std::fs::create_dir_all(&dir).unwrap();
            let file = dir.join(format!("{name}_{number}.hex"));
            std::fs::write(&file, contents).unwrap();
            text.replace("\"memory/one.g.hex\"", &format!("\"{}\"", file.display()))
        }
        None => text,
    }
}

/// Checks every case on the same random inputs here and in Verilog:
/// every output, bit for bit. Returns how many lines were compared.
fn check(name: &str, cases: &[Case], vectors: usize, written: bool) -> usize {
    let mut rng = Rng(11);
    let mut ours = Vec::new();
    let (mut modules, mut bench) = (String::new(), String::from("module tb;\n"));
    let mut blocks = BTreeMap::new();
    for (number, case) in cases.iter().enumerate() {
        let what = case.what();
        let project = module(case);
        let mut session =
            Session::new(&project, PowerUp::X).unwrap_or_else(|error| panic!("{what}: {error}"));
        // The Verilog: a module with the same ports.
        let port = |dir: &str, (pin, width): &(&str, u32)| {
            format!("{dir} [{}:0] {}", width - 1, pin.to_lowercase())
        };
        let ports: Vec<String> = case
            .ins
            .iter()
            .map(|pin| port("input", pin))
            .chain(case.outs.iter().map(|pin| port("output", pin)))
            .collect();
        modules.push_str(&verilog_of(
            name,
            number,
            case,
            &project,
            &ports,
            written,
            &mut blocks,
        ));
        let mut wiring = Vec::new();
        for (pin, width) in &case.ins {
            let pin = pin.to_lowercase();
            writeln!(bench, "  reg [{}:0] {pin}_{number};", width - 1).unwrap();
            wiring.push(format!(".{pin}({pin}_{number})"));
        }
        for (pin, width) in &case.outs {
            let pin = pin.to_lowercase();
            writeln!(bench, "  wire [{}:0] {pin}_{number};", width - 1).unwrap();
            wiring.push(format!(".{pin}({pin}_{number})"));
        }
        writeln!(bench, "  c{number} u{number}({});", wiring.join(", ")).unwrap();
        writeln!(bench, "  initial begin\n    #{number};").unwrap();
        for _ in 0..vectors {
            let mut line = format!("{number}");
            for (pin, width) in &case.ins {
                let (pin, value) = (pin.to_lowercase(), rng.hex(*width));
                session
                    .set_text(&pin, &format!("0x{value}"))
                    .unwrap_or_else(|error| panic!("{what}: {error}"));
                writeln!(bench, "    {pin}_{number} = {width}'h{value};").unwrap();
                write!(line, " {value}").unwrap();
            }
            line.push_str(" =");
            for (pin, _) in &case.outs {
                let value = session.value_of(&pin.to_lowercase()).unwrap();
                write!(line, " {value}").unwrap();
            }
            ours.push(line);
            let shown = |pins: &[(&str, u32)]| -> Vec<String> {
                let names = pins.iter().map(|(pin, _)| pin.to_lowercase());
                names.map(|pin| format!("{pin}_{number}")).collect()
            };
            // The same line as is made here: the inputs in hex, and
            // the outputs bit by bit.
            let mut form = format!("{number}");
            form.push_str(&" %h".repeat(case.ins.len()));
            form.push_str(" =");
            form.push_str(&" %b".repeat(case.outs.len()));
            let mut names = shown(&case.ins);
            names.extend(shown(&case.outs));
            writeln!(bench, "    #1 $display(\"{form}\", {});", names.join(", ")).unwrap();
        }
        bench.push_str("  end\n");
    }
    bench.push_str("endmodule\n");
    let blocks: String = blocks.values().map(String::as_str).collect();
    let said = icarus(name, &format!("{blocks}{modules}{bench}"));
    let mut theirs: Vec<&str> = said.lines().collect();
    let mut mine: Vec<&str> = ours.iter().map(String::as_str).collect();
    theirs.sort_unstable();
    mine.sort_unstable();
    assert_eq!(mine.len(), cases.len() * vectors);
    for (ours, theirs) in mine.iter().zip(&theirs) {
        let case: usize = ours.split(' ').next().unwrap().parse().unwrap();
        assert_eq!(
            ours,
            theirs,
            "{name}: {}: this, and Icarus",
            cases[case].what()
        );
    }
    assert_eq!(mine.len(), theirs.len(), "{name}");
    mine.len()
}

/// The inputs `A`, `B` and on, each `width` wide.
fn letters(count: usize, width: u32) -> Vec<(&'static str, u32)> {
    LETTERS[..count].iter().map(|pin| (*pin, width)).collect()
}

/// How many bits it takes to count to `count`.
fn clog2(count: usize) -> u32 {
    (count as u64).next_power_of_two().trailing_zeros()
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
                let terms: Vec<String> =
                    LETTERS[..inputs].iter().map(|l| l.to_lowercase()).collect();
                let joined = terms.join(&format!(" {operator} "));
                let value = if inverted {
                    format!("~({joined})")
                } else {
                    joined
                };
                cases.push(Case::new(
                    of,
                    &[("INPUTS", inputs as u64), ("WIDTH", u64::from(width))],
                    &letters(inputs, width),
                    &[("Y", width)],
                    format!("assign y = {value};"),
                ));
            }
        }
    }
    // A buffer, an inverter and a tristate buffer, which have one data
    // input and no number.
    for width in [1, 8, 64] {
        let wide = [("WIDTH", u64::from(width))];
        cases.push(Case::new(
            "buf",
            &wide,
            &[("A", width)],
            &[("Y", width)],
            "assign y = a;",
        ));
        cases.push(Case::new(
            "not",
            &wide,
            &[("A", width)],
            &[("Y", width)],
            "assign y = ~a;",
        ));
        cases.push(Case::new(
            "tristate",
            &wide,
            &[("A", width), ("EN", 1)],
            &[("Y", width)],
            format!("assign y = en ? a : {width}'bz;"),
        ));
    }
    let compared = check("gates", &cases, 24, false) + check("gates_written", &cases, 24, true);
    println!(
        "gates: {} blocks as drawn, {compared} sets of inputs, the same as Verilog under Icarus",
        cases.len()
    );
    assert_eq!(cases.len(), 6 * 7 * 5 + 9);
}

#[test]
#[ignore = "needs iverilog; run with `cargo xtask blocks`"]
fn arithmetic_compare_and_bus() {
    let mut cases = Vec::new();
    for width in [2u32, 3, 8, 16, 33, 64] {
        let wide = [("WIDTH", u64::from(width))];
        let ab = [("A", width), ("B", width)];
        let y = [("Y", width)];
        cases.push(Case::new("add", &wide, &ab, &y, "assign y = a + b;"));
        cases.push(Case::new("sub", &wide, &ab, &y, "assign y = a - b;"));
        cases.push(Case::new(
            "neg",
            &wide,
            &[("A", width)],
            &y,
            "assign y = -a;",
        ));
        // With a carry or borrow in and out, and with only one out.
        cases.push(Case::new(
            "add",
            &wide,
            &[("A", width), ("B", width), ("CIN", 1)],
            &[("Y", width), ("COUT", 1)],
            "assign {cout, y} = a + b + cin;",
        ));
        cases.push(Case::new(
            "add",
            &wide,
            &ab,
            &[("Y", width), ("COUT", 1)],
            "assign {cout, y} = a + b;",
        ));
        cases.push(Case::new(
            "sub",
            &wide,
            &[("A", width), ("B", width), ("BIN", 1)],
            &[("Y", width), ("BOUT", 1)],
            "assign {bout, y} = {1'b0, a} - {1'b0, b} - bin;",
        ));
        cases.push(Case::new(
            "sub",
            &wide,
            &ab,
            &[("Y", width), ("BOUT", 1)],
            "assign {bout, y} = {1'b0, a} - {1'b0, b};",
        ));
        cases.push(Case::new(
            "sub",
            &wide,
            &[("A", width), ("B", width), ("BIN", 1)],
            &y,
            "assign y = a - b - bin;",
        ));
        for (of, verilog) in [
            ("reduce_and", "&a"),
            ("reduce_or", "|a"),
            ("reduce_xor", "^a"),
        ] {
            cases.push(Case::new(
                of,
                &wide,
                &[("A", width)],
                &[("Y", 1)],
                format!("assign y = {verilog};"),
            ));
        }
        // The amount to shift by is as wide as counts the bits.
        let amount = clog2(width as usize);
        let shifted = [("A", width), ("B", amount)];
        cases.push(Case::new("shl", &wide, &shifted, &y, "assign y = a << b;"));
        cases.push(Case::new("shr", &wide, &shifted, &y, "assign y = a >> b;"));
        cases.push(Case::new(
            "shr",
            &[("WIDTH", u64::from(width)), ("SIGNED", 1)],
            &shifted,
            &y,
            "assign y = $signed(a) >>> b;",
        ));
        for (of, operator) in [("eq", "=="), ("ne", "!="), ("lt", "<"), ("le", "<=")] {
            cases.push(Case::new(
                of,
                &wide,
                &ab,
                &[("Y", 1)],
                format!("assign y = a {operator} b;"),
            ));
        }
        for (of, operator) in [("lt", "<"), ("le", "<=")] {
            cases.push(Case::new(
                of,
                &[("WIDTH", u64::from(width)), ("SIGNED", 1)],
                &ab,
                &[("Y", 1)],
                format!("assign y = $signed(a) {operator} $signed(b);"),
            ));
        }
        // A product is twice as wide, so here only up to 32 bits.
        if width <= 32 {
            let twice = [("Y", width * 2)];
            cases.push(Case::new("mul", &wide, &ab, &twice, "assign y = a * b;"));
            cases.push(Case::new(
                "mul",
                &[("WIDTH", u64::from(width)), ("SIGNED", 1)],
                &ab,
                &twice,
                "assign y = $signed(a) * $signed(b);",
            ));
        }
    }
    // Made wider, with zeros and with the sign.
    for (from, to) in [(1u32, 2u32), (3, 8), (8, 8), (8, 16), (16, 64), (33, 40)] {
        for (signed, verilog) in [(0, "a"), (1, "$signed(a)")] {
            cases.push(Case::new(
                "extend",
                &[
                    ("IN_WIDTH", u64::from(from)),
                    ("WIDTH", u64::from(to)),
                    ("SIGNED", signed),
                ],
                &[("A", from)],
                &[("Y", to)],
                format!("assign y = {verilog};"),
            ));
        }
    }
    // A tap, anywhere along its bus.
    for (from, offset, width) in [
        (8u32, 0u32, 8u32),
        (8, 4, 4),
        (8, 7, 1),
        (33, 30, 3),
        (64, 16, 32),
    ] {
        cases.push(Case::new(
            "slice",
            &[
                ("IN_WIDTH", u64::from(from)),
                ("OFFSET", u64::from(offset)),
                ("WIDTH", u64::from(width)),
            ],
            &[("A", from)],
            &[("Y", width)],
            format!("assign y = a[{}:{offset}];", offset + width - 1),
        ));
    }
    // A join of two to eight, each input of a width of its own: the
    // first is the upper bits.
    let widths: [u32; 8] = [3, 1, 8, 5, 2, 7, 4, 6];
    let params = [
        "A_WIDTH", "B_WIDTH", "C_WIDTH", "D_WIDTH", "E_WIDTH", "F_WIDTH", "G_WIDTH", "H_WIDTH",
    ];
    for inputs in 2..=8usize {
        let mut given: Vec<(&'static str, u64)> = vec![("INPUTS", inputs as u64)];
        given.extend(
            params[..inputs]
                .iter()
                .zip(&widths)
                .map(|(name, width)| (*name, u64::from(*width))),
        );
        let ins: Vec<(&'static str, u32)> = LETTERS[..inputs].iter().copied().zip(widths).collect();
        let names: Vec<String> = LETTERS[..inputs].iter().map(|l| l.to_lowercase()).collect();
        let total: u32 = widths[..inputs].iter().sum();
        cases.push(Case::new(
            "join",
            &given,
            &ins,
            &[("Y", total)],
            format!("assign y = {{{}}};", names.join(", ")),
        ));
    }
    // A constant.
    for (width, value) in [(1u32, 1u64), (8, 0xa5), (33, 0x1_0000_0001)] {
        cases.push(Case::new(
            "const",
            &[("WIDTH", u64::from(width)), ("VALUE", value)],
            &[],
            &[("Y", width)],
            format!("assign y = {width}'h{value:x};"),
        ));
    }
    let compared =
        check("arithmetic", &cases, 24, false) + check("arithmetic_written", &cases, 24, true);
    println!(
        "arithmetic, compare and bus: {} blocks as drawn, {compared} sets of inputs, the same as Verilog under Icarus",
        cases.len()
    );
}

#[test]
#[ignore = "needs iverilog; run with `cargo xtask blocks`"]
fn select() {
    let mut cases = Vec::new();
    for count in 2..=16usize {
        let bits = clog2(count);
        let names: Vec<String> = LETTERS[..count].iter().map(|l| l.to_lowercase()).collect();
        // A mux: the input the select names, and nothing past the last.
        for width in [1u32, 8, 33] {
            let mut ins = letters(count, width);
            ins.push(("S", bits));
            let chosen: Vec<String> = names
                .iter()
                .enumerate()
                .map(|(number, name)| format!("s == {number} ? {name} :"))
                .collect();
            cases.push(Case::new(
                "mux",
                &[("INPUTS", count as u64), ("WIDTH", u64::from(width))],
                &ins,
                &[("Y", width)],
                format!("assign y = {} {width}'d0;", chosen.join(" ")),
            ));
        }
        // A decoder, with its enable and without.
        let outs: Vec<(&'static str, u32)> = OUTS[..count].iter().map(|pin| (*pin, 1)).collect();
        for enabled in [false, true] {
            let mut ins = vec![("A", bits)];
            if enabled {
                ins.push(("EN", 1));
            }
            let lines: Vec<String> = (0..count)
                .map(|number| {
                    let gate = if enabled { "en && " } else { "" };
                    format!("assign y{number} = {gate}(a == {number});")
                })
                .collect();
            cases.push(Case::new(
                "decoder",
                &[("OUTPUTS", count as u64)],
                &ins,
                &outs,
                lines.join("\n"),
            ));
        }
        // An encoder: the last input that is 1, and whether any is.
        let later: Vec<String> = names
            .iter()
            .enumerate()
            .skip(1)
            .map(|(number, name)| format!("if ({name}) r = {number};"))
            .collect();
        cases.push(Case::new(
            "encoder",
            &[("INPUTS", count as u64)],
            &letters(count, 1),
            &[("Y", bits), ("ANY", 1)],
            format!(
                "reg [{}:0] r;\nalways @* begin r = 0; {} end\nassign y = r;\nassign any = {};",
                bits - 1,
                later.join(" "),
                names.join(" | ")
            ),
        ));
    }
    // A `mux2`, as a drawing kept from before there was a `mux`.
    for width in [1u32, 8] {
        cases.push(Case::new(
            "mux2",
            &[("WIDTH", u64::from(width))],
            &[("A", width), ("B", width), ("S", 1)],
            &[("Y", width)],
            "assign y = s ? b : a;",
        ));
    }
    let compared = check("select", &cases, 40, false) + check("select_written", &cases, 40, true);
    println!(
        "select: {} blocks as drawn, {compared} sets of inputs, the same as Verilog under Icarus",
        cases.len()
    );
    assert_eq!(cases.len(), 15 * (3 + 2 + 1) + 2);
}

/// Checks every case through a run of steps here and in Verilog: at
/// each step one input changes, the clock more often than the others,
/// and every output is compared. One at a time, so that neither side
/// has to say which of two inputs that change together comes first.
/// Returns how many lines were compared.
fn check_steps(name: &str, cases: &[Case], steps: usize, written: bool) -> usize {
    let mut rng = Rng(29);
    let mut ours = Vec::new();
    let (mut modules, mut bench) = (String::new(), String::from("module tb;\n"));
    let mut blocks = BTreeMap::new();
    for (number, case) in cases.iter().enumerate() {
        let what = case.what();
        let project = module(case);
        let mut session =
            Session::new(&project, PowerUp::X).unwrap_or_else(|error| panic!("{what}: {error}"));
        let port = |dir: &str, (pin, width): &(&str, u32)| {
            format!("{dir} [{}:0] {}", width - 1, pin.to_lowercase())
        };
        let ports: Vec<String> = case
            .ins
            .iter()
            .map(|pin| port("input", pin))
            .chain(case.outs.iter().map(|pin| port("output", pin)))
            .collect();
        modules.push_str(&verilog_of(
            name,
            number,
            case,
            &project,
            &ports,
            written,
            &mut blocks,
        ));
        let mut wiring = Vec::new();
        for (pin, width) in &case.ins {
            let pin = pin.to_lowercase();
            writeln!(bench, "  reg [{}:0] {pin}_{number};", width - 1).unwrap();
            wiring.push(format!(".{pin}({pin}_{number})"));
        }
        for (pin, width) in &case.outs {
            let pin = pin.to_lowercase();
            writeln!(bench, "  wire [{}:0] {pin}_{number};", width - 1).unwrap();
            wiring.push(format!(".{pin}({pin}_{number})"));
        }
        writeln!(bench, "  c{number} u{number}({});", wiring.join(", ")).unwrap();
        writeln!(bench, "  initial begin").unwrap();
        // Every input known to begin with: the clock low, the rest 0.
        for (pin, width) in &case.ins {
            let pin = pin.to_lowercase();
            session.set_text(&pin, "0").unwrap();
            writeln!(bench, "    {pin}_{number} = {width}'h0;").unwrap();
        }
        writeln!(bench, "    #1;").unwrap();
        let mut clock = 0;
        let names: Vec<String> = case
            .outs
            .iter()
            .map(|(pin, _)| format!("{}_{number}", pin.to_lowercase()))
            .collect();

        let form = " %b".repeat(case.outs.len());
        for step in 0..steps {
            let others: Vec<&(&str, u32)> =
                case.ins.iter().filter(|(pin, _)| *pin != "CLK").collect();
            let toggle = others.is_empty()
                || (case.ins.iter().any(|(pin, _)| *pin == "CLK") && rng.next().is_multiple_of(3));
            let (pin, value, width) = if toggle {
                clock ^= 1;
                ("clk".to_owned(), format!("{clock}"), 1)
            } else {
                let (pin, width) = others[(rng.next() % others.len() as u64) as usize];
                (pin.to_lowercase(), rng.hex(*width), *width)
            };
            session
                .set_text(&pin, &format!("0x{value}"))
                .unwrap_or_else(|error| panic!("{what}: {error}"));
            writeln!(bench, "    {pin}_{number} = {width}'h{value};").unwrap();
            let mut line = format!("{number} {step} =");
            for (pin, _) in &case.outs {
                let value = session.value_of(&pin.to_lowercase()).unwrap();
                write!(line, " {value}").unwrap();
            }
            ours.push(line);
            writeln!(
                bench,
                "    #1 $display(\"{number} {step} ={form}\", {});",
                names.join(", ")
            )
            .unwrap();
        }
        bench.push_str("  end\n");
    }

    bench.push_str("endmodule\n");
    let blocks: String = blocks.values().map(String::as_str).collect();
    let said = icarus(name, &format!("{blocks}{modules}{bench}"));
    let mut theirs: Vec<&str> = said.lines().collect();
    let mut mine: Vec<&str> = ours.iter().map(String::as_str).collect();
    theirs.sort_unstable();
    mine.sort_unstable();
    assert_eq!(mine.len(), cases.len() * steps);
    for (ours, theirs) in mine.iter().zip(&theirs) {
        let case: usize = ours.split(' ').next().unwrap().parse().unwrap();
        assert_eq!(
            ours,
            theirs,
            "{name}: {}: this, and Icarus",
            cases[case].what()
        );
    }
    assert_eq!(mine.len(), theirs.len(), "{name}");
    mine.len()
}

#[test]
#[ignore = "needs iverilog; run with `cargo xtask blocks`"]
fn storage() {
    let mut cases = Vec::new();
    // Every kind of register: each edge, with and without its enable
    // and its reset, and a reset on the clock or at once.
    for width in [1u32, 8, 33] {
        let reset_value: u64 = if width == 1 { 1 } else { 0x5a };
        for falling in [0, 1] {
            for at_once in [0, 1] {
                for (enable, reset) in [(false, false), (true, false), (false, true), (true, true)]
                {
                    if at_once == 1 && !reset {
                        continue;
                    }
                    let mut ins = vec![("CLK", 1), ("D", width)];
                    if enable {
                        ins.push(("EN", 1));
                    }
                    if reset {
                        ins.push(("RST", 1));
                    }
                    let edge = if falling == 1 { "negedge" } else { "posedge" };
                    let events = match (reset, at_once) {
                        (true, 1) => format!("{edge} clk or posedge rst"),
                        _ => format!("{edge} clk"),
                    };
                    let load = if enable { "if (en) r <= d;" } else { "r <= d;" };
                    let body = match reset {
                        true => format!("if (rst) r <= {width}'h{reset_value:x}; else {load}"),
                        false => load.to_owned(),
                    };
                    cases.push(Case::new(
                        "reg",
                        &[
                            ("WIDTH", u64::from(width)),
                            ("RESET_VALUE", reset_value),
                            ("FALLING", falling),
                            ("ASYNC", at_once),
                        ],
                        &ins,
                        &[("Q", width)],
                        format!(
                            "reg [{}:0] r;\nassign q = r;\nalways @({events}) {body}",
                            width - 1
                        ),
                    ));
                }
            }
        }
        cases.push(Case::new(
            "latch",
            &[("WIDTH", u64::from(width))],
            &[("D", width), ("EN", 1)],
            &[("Q", width)],
            format!(
                "reg [{}:0] r;\nassign q = r;\nalways @(d or en) if (en) r = d;",
                width - 1
            ),
        ));
        cases.push(Case::new(
            "sr_latch",
            &[("WIDTH", u64::from(width))],
            &[("S", width), ("R", width)],
            &[("Q", width)],
            format!(
                "reg [{}:0] held;\nassign q = held;\nalways @(s or r) held = (held | s) & ~r;",
                width - 1
            ),
        ));
    }
    // A memory of each kind: read at once and on the clock, with one
    // read port and with two, and a rom. Some words given in its file,
    // some not.
    let contents = "// the first words\n01 23 45 67\n8_9 ab cd\nx ef\n";
    for (width, abits) in [(8u32, 4u32), (16, 3), (33, 2)] {
        let words: Vec<&str> = contents
            .lines()
            .map(|line| line.split("//").next().unwrap())
            .flat_map(str::split_whitespace)
            .take(1 << abits)
            .collect();
        let init: Vec<String> = words
            .iter()
            .enumerate()
            .map(|(address, word)| {
                let word = word.replace('_', "");
                format!("mem[{address}] = {width}'h{word};")
            })
            .collect();
        let memory = format!(
            "reg [{}:0] mem [0:{}];\ninitial begin {} end",
            width - 1,
            (1 << abits) - 1,
            init.join(" ")
        );
        let given: String = words.iter().map(|word| format!("{word}\n")).collect();
        for read in [0u64, 1] {
            for two in [false, true] {
                let mut ins = vec![
                    ("CLK", 1),
                    ("WE", 1),
                    ("WADDR", abits),
                    ("WDATA", width),
                    ("RADDR", abits),
                ];
                let mut outs = vec![("RDATA", width)];
                if two {
                    ins.push(("RADDR2", abits));
                    outs.push(("RDATA2", width));
                }
                let reads = match (read, two) {
                    (0, false) => "assign rdata = mem[raddr];".to_owned(),
                    (0, true) => {
                        "assign rdata = mem[raddr];\nassign rdata2 = mem[raddr2];".to_owned()
                    }
                    (_, false) => format!(
                        "reg [{}:0] q1;\nassign rdata = q1;\nalways @(posedge clk) q1 <= mem[raddr];",
                        width - 1
                    ),
                    (_, true) => format!(
                        "reg [{0}:0] q1, q2;\nassign rdata = q1;\nassign rdata2 = q2;\nalways @(posedge clk) begin q1 <= mem[raddr]; q2 <= mem[raddr2]; end",
                        width - 1
                    ),
                };
                let mut case = Case::new(
                    "ram",
                    &[
                        ("WIDTH", u64::from(width)),
                        ("ADDR_WIDTH", u64::from(abits)),
                        ("READ", read),
                    ],
                    &ins,
                    &outs,
                    format!(
                        "{memory}\nalways @(posedge clk) if (we) mem[waddr] <= wdata;\n{reads}"
                    ),
                );
                case.memory = Some(given.clone());
                cases.push(case);
            }
        }
        let mut case = Case::new(
            "rom",
            &[
                ("WIDTH", u64::from(width)),
                ("ADDR_WIDTH", u64::from(abits)),
            ],
            &[("ADDR", abits)],
            &[("DATA", width)],
            format!("{memory}\nassign data = mem[addr];"),
        );
        case.memory = Some(given);
        cases.push(case);
    }
    let compared = check_steps("storage", &cases, 200, false)
        + check_steps("storage_written", &cases, 200, true);
    println!(
        "storage: {} blocks as drawn, {compared} steps, the same as Verilog under Icarus",
        cases.len()
    );
}

#[test]
#[ignore = "needs iverilog; run with `cargo xtask blocks`"]
fn alu() {
    let ops: [(&str, u64); 16] = [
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
    let mut cases = Vec::new();
    for width in [8u32, 16, 32] {
        // The last two again with a carry in.
        for (kept, carry_in) in [
            (65535u64, false),
            (0b10_0000_0001, false),
            (0b01_0101_0110, false),
            (0b1111_1100_0000_0000, false),
            (65535, true),
            (0b01_0000_0001, true),
        ] {
            let w = width - 1;
            let bits = clog2(width as usize).max(1);
            let shift = format!("b[{}:0]", bits - 1);
            let has = |name: &str| {
                let index = ops.iter().position(|(each, _)| *each == name).unwrap();
                kept >> index & 1 == 1
            };
            let result = |name: &str| -> String {
                match name {
                    "ADD" => "sum[W:0]".to_owned(),
                    "SUB" => "difference[W:0]".to_owned(),
                    "SLL" => format!("a << {shift}"),
                    "SRL" => format!("a >> {shift}"),
                    "SRA" => format!("$signed(a) >>> {shift}"),
                    "SLT" => "{{W{1'b0}}, $signed(a) < $signed(b)}".to_owned(),
                    "SLTU" => "{{W{1'b0}}, a < b}".to_owned(),
                    "XOR" => "a ^ b".to_owned(),
                    "OR" => "a | b".to_owned(),
                    "AND" => "a & b".to_owned(),
                    // Turned left: what leaves the top, in at the bottom.
                    "ROL" => format!("(a << {shift}) | (a >> ({width} - {shift}))"),
                    "MIN" => "$signed(a) < $signed(b) ? a : b".to_owned(),
                    "MAX" => "$signed(a) < $signed(b) ? b : a".to_owned(),
                    "XNOR" => "~(a ^ b)".to_owned(),
                    "ORN" => "a | ~b".to_owned(),
                    _ => "a & ~b".to_owned(),
                }
            };
            let arms: Vec<String> = ops
                .iter()
                .filter(|(name, _)| has(name))
                .map(|(name, code)| format!("      4'd{code}: r = {};", result(name)))
                .collect();
            let carry_add = if has("ADD") {
                "op == 4'd0 ? sum[W + 1] :"
            } else {
                ""
            };
            let carry_sub = if has("SUB") {
                "op == 4'd8 ? !difference[W + 1] :"
            } else {
                ""
            };
            let over_add = if has("ADD") {
                "op == 4'd0 ? (a[W] == b[W]) && (sum[W] != a[W]) :"
            } else {
                ""
            };
            let over_sub = if has("SUB") {
                "op == 4'd8 ? (a[W] != b[W]) && (difference[W] != a[W]) :"
            } else {
                ""
            };
            let verilog = format!(
                "localparam W = {w};\n{}wire [W + 1:0] sum = {{1'b0, a}} + {{1'b0, b}} + cin;\nwire [W + 1:0] difference = {{1'b0, a}} - {{1'b0, b}} - cin;\nreg [W:0] r;\nalways @* begin\n  case (op)\n{}\n      default: r = 0;\n  endcase\nend\nassign y = r;\nassign zero = r == 0;\nassign neg = r[W];\nassign carry = {carry_add} {carry_sub} 1'b0;\nassign overflow = {over_add} {over_sub} 1'b0;",
                if carry_in { "" } else { "wire cin = 1'b0;\n" },
                arms.join("\n")
            );
            let mut ins = vec![("A", width), ("B", width), ("OP", 4)];
            if carry_in {
                ins.push(("CIN", 1));
            }
            cases.push(Case::new(
                "alu",
                &[("WIDTH", u64::from(width)), ("OPS", kept)],
                &ins,
                &[
                    ("Y", width),
                    ("ZERO", 1),
                    ("NEG", 1),
                    ("CARRY", 1),
                    ("OVERFLOW", 1),
                ],
                verilog,
            ));
        }
    }
    let compared = check("alu", &cases, 200, false) + check("alu_written", &cases, 200, true);
    println!(
        "alu: {} blocks as drawn, {compared} sets of inputs, the same as Verilog under Icarus",
        cases.len()
    );
}
