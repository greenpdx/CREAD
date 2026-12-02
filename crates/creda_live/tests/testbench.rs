//! Testbenches in Verilog played on drawn projects: the testbenches of
//! `tests/designs`, written for Icarus, on the projects drawn to be those
//! designs. Each prints what Icarus printed (`expect.log`), and the
//! design's ports have at every instant what they had under Icarus.

use std::path::{Path, PathBuf};

use creda_live::testbench::{Options, play};
use creda_schem::Project;
use creda_schem::file::{read_memories, read_project_with};
use creda_sim::PowerUp;

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn listed(dir: &Path, end: &str) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(dir)
        .map(|entries| {
            entries
                .filter_map(|entry| entry.ok()?.file_name().into_string().ok())
                .filter(|name| name.ends_with(end))
                .collect()
        })
        .unwrap_or_default();
    names.sort();
    names
}

/// A project of `tests/projects`, its Verilog blocks and memories too.
pub fn project(name: &str) -> Project {
    let dir = root().join("tests/projects").join(name);
    let read = |path: PathBuf| {
        std::fs::read_to_string(&path).unwrap_or_else(|error| panic!("{}: {error}", path.display()))
    };
    let modules: Vec<(String, String)> = listed(&dir.join("modules"), ".ron")
        .into_iter()
        .map(|file| (file.clone(), read(dir.join("modules").join(&file))))
        .collect();
    let verilog: Vec<(String, String, String)> = listed(&dir.join("verilog"), ".json")
        .into_iter()
        .map(|file| {
            let name = file.trim_end_matches(".json").to_owned();
            let source = std::fs::read_to_string(dir.join("verilog").join(format!("{name}.v")))
                .unwrap_or_default();
            (name, source, read(dir.join("verilog").join(&file)))
        })
        .collect();
    let mut project = read_project_with(&read(dir.join("creda.toml")), &modules, &verilog).unwrap();
    let memory: Vec<(String, String)> = listed(&dir.join("memory"), ".hex")
        .into_iter()
        .map(|file| (file.clone(), read(dir.join("memory").join(&file))))
        .collect();
    read_memories(&mut project, &memory).unwrap();
    project
}

/// The projects drawn to be designs with testbenches.
const BOTH: &[&str] = &[
    "alu_demo", "counter", "fsm", "levels", "mini_alu", "regfile", "vblock",
];

#[test]
fn each_testbench_prints_what_icarus_printed() {
    for name in BOTH {
        let bench = root().join("tests/designs").join(name).join("tb.v");
        let text = std::fs::read_to_string(&bench).unwrap();
        let run = play(
            &project(name),
            &bench.display().to_string(),
            &text,
            &Options::default(),
        )
        .unwrap_or_else(|problems| panic!("{name}: {}", problems.join("\n")));
        let expected =
            std::fs::read_to_string(root().join("tests/designs").join(name).join("expect.log"))
                .unwrap();
        assert_eq!(run.log(), expected, "{name}: what it printed");
        assert!(run.failures.is_empty(), "{name}: {:?}", run.failures);
        assert!(run.finished, "{name}: ended by $finish");
    }
}

/// What each of `codes` holds at the end of each instant of a VCD, by
/// time in `per` of its units to a nanosecond.
fn instants(
    vcd: &creda_wave::vcd::Vcd,
    codes: &[u32],
    per: u64,
) -> std::collections::BTreeMap<u64, Vec<Option<creda_core::value::Value>>> {
    let mut out = std::collections::BTreeMap::new();
    let mut now = vec![None; codes.len()];
    for change in &vcd.changes {
        if let Some(place) = codes.iter().position(|code| *code == change.code) {
            now[place] = Some(change.value.clone());
        }
        out.insert(change.time / per, now.clone());
    }
    out
}

#[test]
fn the_ports_have_what_they_had_under_icarus_at_every_instant() {
    for (name, power_up, file) in BOTH.iter().flat_map(|name| {
        [
            (name, PowerUp::X, "ref.vcd"),
            (name, PowerUp::Zero, "ref_zero.vcd"),
        ]
    }) {
        let bench = root().join("tests/designs").join(name).join("tb.v");
        let text = std::fs::read_to_string(&bench).unwrap();
        let project = project(name);
        let options = Options {
            power_up,
            ..Options::default()
        };
        let run = play(&project, "tb.v", &text, &options).unwrap();
        let reference = root().join("target/ref").join(name).join(file);
        let reference = std::fs::read_to_string(&reference).unwrap_or_else(|_| {
            panic!(
                "run `cargo xtask ref {name}` first: {}",
                reference.display()
            )
        });
        let reference = creda_wave::vcd::Vcd::parse(&reference).unwrap();
        assert_eq!(reference.timescale, "1ps");
        let mut ours = Vec::new();
        creda_live::vcd::export(&run.session, name, &mut ours).unwrap();
        let ours = creda_wave::vcd::Vcd::parse(&String::from_utf8(ours).unwrap()).unwrap();
        let ports: Vec<String> = project.modules[&project.top]
            .ports
            .iter()
            .map(|port| port.name.clone())
            .collect();
        let their_codes: Vec<u32> = ports
            .iter()
            .map(|port| reference.code(&format!("tb.dut.{port}")).unwrap())
            .collect();
        let our_codes: Vec<u32> = ports
            .iter()
            .map(|port| ours.code(&format!("{name}.{port}")).unwrap())
            .collect();
        let theirs = instants(&reference, &their_codes, 1000);
        let mine = instants(&ours, &our_codes, 1);
        let mut times: Vec<u64> = theirs.keys().chain(mine.keys()).copied().collect();
        times.sort_unstable();
        times.dedup();
        assert_eq!(
            run.session.time(),
            *theirs.keys().last().unwrap(),
            "{name}: the run ends where Icarus's did"
        );
        for time in &times {
            let their = &theirs.range(..=time).next_back().unwrap().1;
            let our = &mine.range(..=time).next_back().unwrap().1;
            for (at, port) in ports.iter().enumerate() {
                assert_eq!(our[at], their[at], "{name}, {file}: `{port}` at {time} ns");
            }
        }
    }
}

/// What a testbench prints under Icarus with a design's Verilog, its own
/// lines (warnings, `$finish`) left out.
fn icarus(bench: &Path, design: &[PathBuf]) -> String {
    let built = root().join("target").join(format!(
        "{}.vvp",
        bench.file_stem().unwrap().to_str().unwrap()
    ));
    let compile = std::process::Command::new("iverilog")
        .args(["-g2012", "-o"])
        .arg(&built)
        .arg(bench)
        .args(design)
        .output()
        .expect("iverilog must be installed");
    assert!(
        compile.status.success(),
        "{}",
        String::from_utf8_lossy(&compile.stderr)
    );
    let run = std::process::Command::new("vvp")
        .arg("-n")
        .arg(&built)
        .output()
        .unwrap();
    String::from_utf8_lossy(&run.stdout)
        .lines()
        .filter(|line| {
            !(line.starts_with("VCD ")
                || line.starts_with("WARNING:")
                || line.contains("$finish called"))
        })
        .map(|line| format!("{line}\n"))
        .collect()
}

#[test]
#[ignore = "needs Icarus Verilog"]
fn the_parts_of_verilog_a_testbench_uses_as_icarus_has_them() {
    let bench = root().join("tests/benches/mini_alu_features.v");
    let text = std::fs::read_to_string(&bench).unwrap();
    let theirs = icarus(&bench, &[root().join("tests/designs/mini_alu/mini_alu.v")]);
    let run = play(
        &project("mini_alu"),
        "mini_alu_features.v",
        &text,
        &Options::default(),
    )
    .unwrap_or_else(|problems| panic!("{}", problems.join("\n")));
    let ours = run.log();
    for (line, (mine, icarus)) in ours.lines().zip(theirs.lines()).enumerate() {
        assert_eq!(mine, icarus, "line {} of what was printed", line + 1);
    }
    assert_eq!(
        ours.lines().count(),
        theirs.lines().count(),
        "as many lines:\n{ours}"
    );
    assert!(theirs.lines().count() > 40);
}

fn run(name: &str, text: &str) -> creda_live::testbench::Run {
    play(&project(name), "tb.v", text, &Options::default())
        .unwrap_or_else(|problems| panic!("{}", problems.join("\n")))
}

fn problems(name: &str, text: &str) -> Vec<String> {
    match play(&project(name), "tb.v", text, &Options::default()) {
        Ok(_) => panic!("played, though it should not have been"),
        Err(problems) => problems,
    }
}

#[test]
fn what_wakes_on_an_edge_sees_the_design_before_it() {
    // As Icarus has it: a register's output read by what the edge wakes
    // is the value it had before the edge, so a model of a memory takes
    // a store the design ends on that edge. Icarus printed these lines.
    let text = "module testbench();\n\
                reg clk = 0, rst = 1, en = 1;\n\
                wire [7:0] q;\n\
                wire wrap;\n\
                reg [7:0] seen = 0;\n\
                reg [7:0] read_at_edge;\n\
                always #5 clk = ~clk;\n\
                counter dut (.clk(clk), .rst(rst), .en(en), .q(q), .wrap(wrap));\n\
                always @(posedge clk) seen <= q;\n\
                always @(posedge clk) begin\n\
                \x20 read_at_edge = q;\n\
                \x20 if (!rst) $display(\"%0t: q before the edge %0d\", $time, read_at_edge);\n\
                end\n\
                initial begin\n\
                \x20 #12 rst = 0;\n\
                \x20 repeat (4) @(posedge clk);\n\
                \x20 #1 $display(\"%0t: q %0d, seen %0d\", $time, q, seen);\n\
                \x20 $finish;\n\
                end\n\
                endmodule\n";
    let played = run("counter", text);
    assert_eq!(
        played.log(),
        "15: q before the edge 0\n25: q before the edge 1\n35: q before the edge 2\n45: q before the edge 3\n46: q 4, seen 3\n"
    );
    assert!(
        played.failures.is_empty() && played.finished,
        "{:?}",
        played.failures
    );
}

#[test]
fn memories_inside_the_design_are_loaded_and_read_by_the_way_to_them() {
    // As a testbench loads a boot image into a memory model, and checks
    // what a program left in RAM: the words of the two memories of the
    // Verilog block `store`, placed twice, by `dut.a.mem[i]`. Past the
    // end, a write does nothing and a read is X; a block's own wire is
    // read the same way. Icarus printed these lines.
    let text = "module testbench();\n\
                reg clk = 0, we = 0;\n\
                reg [1:0] waddr = 0, raddr = 0;\n\
                reg [7:0] wdata = 0;\n\
                wire [7:0] first, second;\n\
                integer i;\n\
                always #5 clk = ~clk;\n\
                vblock dut (.clk(clk), .we(we), .waddr(waddr), .wdata(wdata), .raddr(raddr), .first(first), .second(second));\n\
                initial begin\n\
                \x20 // Loaded through the hierarchy, as a testbench loads a boot image.\n\
                \x20 for (i = 0; i < 4; i = i + 1) dut.a.mem[i] = 8'h10 + i;\n\
                \x20 dut.b.mem[2] = 8'hc3;\n\
                \x20 dut.a.mem[7] = 8'hff;\n\
                \x20 raddr = 2;\n\
                \x20 @(posedge clk); #1;\n\
                \x20 $display(\"%0t: read %h %h\", $time, first, second);\n\
                \x20 $display(\"%0t: words %h %h %h %h\", $time, dut.a.mem[3], dut.b.mem[2], dut.b.mem[0], dut.a.mem[9]);\n\
                \x20 // Written by the design, read back through the hierarchy.\n\
                \x20 we = 1; waddr = 1; wdata = 8'h5a;\n\
                \x20 @(posedge clk); #1 we = 0;\n\
                \x20 $display(\"%0t: written %h %h, a's rdata %h\", $time, dut.a.mem[1], dut.b.mem[1], dut.a.rdata);\n\
                \x20 // A word changed in place; the design reads it.\n\
                \x20 dut.a.mem[1] = ~dut.a.mem[1];\n\
                \x20 raddr = 1;\n\
                \x20 @(posedge clk); #1;\n\
                \x20 $display(\"%0t: read %h %h\", $time, first, second);\n\
                \x20 $finish;\n\
                end\n\
                endmodule\n\
                ";
    let played = run("vblock", text);
    assert_eq!(
        played.log(),
        "6: read 12 c3\n6: words 13 c3 xx xx\n16: written 5a a5, a's rdata 12\n26: read a5 a5\n"
    );
    assert!(
        played.failures.is_empty() && played.finished,
        "{:?}",
        played.failures
    );
    // A memory is read a word at a time, and only one the design has.
    let with = |line: &str| {
        format!(
            "module testbench();\nreg clk = 0, we = 0;\nreg [1:0] waddr = 0, raddr = 0;\nreg [7:0] wdata = 0;\nwire [7:0] first, second;\nvblock dut (.clk(clk), .we(we), .waddr(waddr), .wdata(wdata), .raddr(raddr), .first(first), .second(second));\ninitial begin\n{line}\nend\nendmodule\n"
        )
    };
    assert_eq!(
        problems("vblock", &with("$display(\"%h\", dut.a.mem);")),
        ["tb.v:8:16: `a.mem` is a memory: read one word of it"]
    );
    assert_eq!(
        problems("vblock", &with("dut.a.nothing[0] = 1;")),
        ["tb.v:8:1: the design has no memory `a.nothing`"]
    );
}

#[test]
fn a_wire_declared_with_a_value_reads_inside_the_design() {
    // Declared before the design is placed, as people put their watch
    // wires at the top: what is inside is read through them, as Icarus
    // reads it. Icarus printed these lines.
    let text = "module testbench();\n\
                reg clk = 0, we = 0;\n\
                reg [1:0] waddr = 0, raddr = 0;\n\
                reg [7:0] wdata = 0;\n\
                wire [7:0] first, second;\n\
                wire [7:0] a_out = dut.a.rdata;\n\
                wire [7:0] b_word = dut.b.mem[1];\n\
                always #5 clk = ~clk;\n\
                vblock dut (.clk(clk), .we(we), .waddr(waddr), .wdata(wdata), .raddr(raddr), .first(first), .second(second));\n\
                initial begin\n\
                \x20 we = 1; waddr = 1; wdata = 8'h3c; raddr = 1;\n\
                \x20 @(posedge clk); #1 we = 0;\n\
                \x20 @(posedge clk); #1;\n\
                \x20 $display(\"%0t: %h %h\", $time, a_out, b_word);\n\
                \x20 $finish;\n\
                end\n\
                endmodule\n";
    let played = run("vblock", text);
    assert_eq!(played.log(), "16: 3c c3\n");
    assert!(
        played.failures.is_empty() && played.finished,
        "{:?}",
        played.failures
    );
}

#[test]
fn what_dumpvars_names_is_kept_with_the_run() {
    use creda_live::testbench::Dump;
    let text = "module testbench();\n\
                reg clk = 0, we = 0;\n\
                reg [1:0] waddr = 0, raddr = 0;\n\
                reg [7:0] wdata = 0;\n\
                wire [7:0] first, second;\n\
                vblock dut (.clk(clk), .we(we), .waddr(waddr), .wdata(wdata), .raddr(raddr), .first(first), .second(second));\n\
                initial begin\n\
                \x20 $dumpfile(\"vblock.vcd\");\n\
                \x20 $dumpvars;\n\
                \x20 $dumpvars(1, dut);\n\
                \x20 $dumpvars(0, dut.a, clk, testbench);\n\
                \x20 #10 $finish;\n\
                end\n\
                endmodule\n";
    let played = run("vblock", text);
    let dump = |levels: u32, from: Option<&str>| Dump {
        levels,
        from: from.map(str::to_owned),
    };
    // A variable of the testbench names nothing of the design.
    assert_eq!(
        played.dumps,
        [
            dump(0, None),
            dump(1, Some("")),
            dump(0, Some("a")),
            dump(0, None)
        ]
    );
    assert_eq!(played.dumpfile.as_deref(), Some("vblock.vcd"));
}

#[test]
fn the_testbenchs_own_wires_are_kept_when_dumpvars_names_it() {
    // Its watch wire and a count of its own, kept as they change; not
    // the regs that are the design's inputs, nor its outputs, nor an
    // array. The waveform asks for them by `tb:` and the name.
    let text = "module testbench();\n\
                reg clk = 0, we = 0;\n\
                reg [1:0] waddr = 0, raddr = 0;\n\
                reg [7:0] wdata = 0;\n\
                wire [7:0] first, second;\n\
                wire [7:0] a_out = dut.a.rdata;\n\
                reg [3:0] count = 0;\n\
                reg [7:0] words [0:3];\n\
                always #5 clk = ~clk;\n\
                always @(posedge clk) count <= count + 1;\n\
                vblock dut (.clk(clk), .we(we), .waddr(waddr), .wdata(wdata), .raddr(raddr), .first(first), .second(second));\n\
                initial begin\n\
                \x20 $dumpvars(1, testbench);\n\
                \x20 we = 1; waddr = 1; wdata = 8'h3c; raddr = 1;\n\
                \x20 @(posedge clk); #1 we = 0;\n\
                \x20 repeat (3) @(posedge clk);\n\
                \x20 #1 $finish;\n\
                end\n\
                endmodule\n";
    let played = run("vblock", text);
    assert!(
        played.failures.is_empty() && played.finished,
        "{:?}",
        played.failures
    );
    let session = &played.session;
    assert_eq!(
        session.watched(),
        [("a_out".to_owned(), 8), ("count".to_owned(), 4)]
    );
    let request = creda_live::wave::Request {
        signals: vec!["tb:a_out".into(), "tb:count".into(), "tb:nothing".into()],
        from: 0,
        to: session.time(),
        columns: 4,
        cursor: Some(20),
    };
    let window = creda_live::wave::window(session, &request);
    let at = |row: usize| {
        window.traces[row]
            .as_ref()
            .and_then(|trace| trace.at_cursor.clone())
    };
    // At 20, two edges in: the word written at 5 read at 15; counted to 2.
    assert_eq!(
        (at(0), at(1)),
        (Some("00111100".to_owned()), Some("0010".to_owned()))
    );
    assert!(window.traces[2].is_none(), "not one of its own");
    // Without $dumpvars naming it, none.
    let without = run(
        "vblock",
        &text.replace("$dumpvars(1, testbench);", "$dumpvars(1, dut);"),
    );
    assert!(without.session.watched().is_empty());
}

#[test]
fn bits_of_a_word_of_an_array_are_given_values() {
    // As a model of a byte-wide memory writes them; Icarus printed these.
    let text = "module testbench();\n\
                reg clk = 0, rst = 1, en = 0;\n\
                wire [7:0] q;\n\
                wire wrap;\n\
                counter dut (.clk(clk), .rst(rst), .en(en), .q(q), .wrap(wrap));\n\
                reg [31:0] mem [0:3];\n\
                integer i;\n\
                initial begin\n\
                \x20 mem[1] = 32'h11223344;\n\
                \x20 mem[1][15:8] = 8'hab;\n\
                \x20 mem[1][31:24] <= 8'hcd;\n\
                \x20 #1 $display(\"%h\", mem[1]);\n\
                \x20 mem[2] = 0;\n\
                \x20 i = 2;\n\
                \x20 mem[i][7 -: 4] = 4'hf;\n\
                \x20 mem[i][0 +: 2] = 2'b11;\n\
                \x20 $display(\"%h\", mem[2]);\n\
                \x20 $finish;\n\
                end\n\
                endmodule\n";
    let played = run("counter", text);
    assert_eq!(played.log(), "cd22ab44\n000000f3\n");
    assert!(
        played.failures.is_empty() && played.finished,
        "{:?}",
        played.failures
    );
    // Bits of what is not an array are selected once.
    let said = problems(
        "counter",
        &text.replace("reg [31:0] mem [0:3];", "reg [31:0] mem;"),
    );
    assert!(
        said.iter()
            .any(|said| said.contains("`mem` is not an array")),
        "{said:?}"
    );
}

#[test]
fn a_testbench_as_people_write_them() {
    // The shape of one written for Icarus: the top placed by name, the
    // run's end by `$finish`, the waveform asked for.
    let text = "module testbench(); \n\
                reg clk = 0, rst = 1, en = 0;\n\
                wire [7:0] q;\n\
                wire wrap;\n\
                always #5 clk = ~clk;\n\
                \x20counter c1( .clk(clk), .rst(rst), .en(en), .q(q), .wrap(wrap)); \n\
                initial begin \n\
                \x20   #12 rst = 0; en = 1;\n\
                \x20   #1000 $finish; \n\
                end \n\
                initial begin \n\
                \x20   $dumpfile(\"testbench.vcd\");\n\
                \x20   $dumpvars(0,testbench);\n\
                end \n\
                endmodule \n";
    let run = run("counter", text);
    assert!(
        run.finished && run.failures.is_empty(),
        "{:?}",
        run.failures
    );
    assert_eq!(run.session.time(), 1012);
    assert_eq!(run.dumpfile.as_deref(), Some("testbench.vcd"));
    assert_eq!(run.module, "testbench");
    // The clock is the session's own, and the count went on with it: a
    // hundred rising edges, from 15 to 1005.
    assert!(matches!(
        run.session
            .inputs()
            .iter()
            .find(|input| input.name == "clk")
            .unwrap()
            .drive,
        creda_live::Drive::Clock {
            period: 10,
            since: 0
        }
    ));
    assert_eq!(run.session.value_of("q").unwrap().to_u64(), Some(100));
    // A clock written another way is a process that gives it values.
    let other = text.replace(
        "always #5 clk = ~clk;",
        "always begin #5 clk = 1; #5 clk = 0; end",
    );
    let again = run_ok(&other);
    assert_eq!(again.session.value_of("q").unwrap().to_u64(), Some(100));
}

fn run_ok(text: &str) -> creda_live::testbench::Run {
    run("counter", text)
}

#[test]
fn what_failed_said_with_its_time_and_line() {
    let text = "module tb;\n\
                reg clk = 0, rst = 1, en = 0;\n\
                wire [7:0] q;\n\
                always #5 clk = ~clk;\n\
                counter dut (.clk(clk), .rst(rst), .en(en), .q(q));\n\
                initial begin\n\
                \x20 #20 rst = 0; en = 1;\n\
                \x20 #50 if (q !== 8'd5) $error(\"q is %0d, not 5\", q);\n\
                \x20 if (q === 8'd5) $display(\"FAIL: q should not be %0d\", q);\n\
                \x20 $display(\"done\");\n\
                \x20 $finish;\n\
                end\n\
                endmodule\n";
    let run = run("counter", text);
    assert_eq!(
        run.failures,
        [creda_live::testbench::Failure {
            time: 70,
            line: 9,
            message: "FAIL: q should not be 5".into()
        }]
    );
    let shown: Vec<(u64, usize, &str, bool)> = run
        .entries
        .iter()
        .map(|entry| (entry.time, entry.line, entry.text.as_str(), entry.failed))
        .collect();
    assert_eq!(
        shown,
        [
            (70, 9, "FAIL: q should not be 5", true),
            (70, 10, "done", false)
        ]
    );
    // `$error`, and a run with no end.
    let erring = text
        .replace("q !== 8'd5", "q === 8'd5")
        .replace("      $finish;\n", "");
    let erring = erring.replace("  $finish;\n", "");
    let options = Options {
        limit: 500,
        ..Options::default()
    };
    let run = play(&project("counter"), "tb.v", &erring, &options).unwrap();
    assert!(!run.finished);
    assert_eq!(
        run.failures[0],
        creda_live::testbench::Failure {
            time: 70,
            line: 8,
            message: "q is 5, not 5".into()
        }
    );
    assert_eq!(run.failures[1].message, "FAIL: q should not be 5");
    assert_eq!(
        run.failures[2].message,
        "stopped at time 500, the limit, before `$finish`"
    );
    assert_eq!(run.session.time(), 500);
    assert_eq!(run.entries[0].text, "ERROR: q is 5, not 5");
    // A loop that never waits is stopped, not run for ever.
    let stuck = text.replace("$display(\"done\");", "forever en = ~en;");
    let options = Options {
        steps: 10_000,
        ..Options::default()
    };
    let run = play(&project("counter"), "tb.v", &stuck, &options).unwrap();
    assert_eq!(
        run.failures.last().unwrap().message,
        "a loop that never waits: the run stopped here"
    );
    assert_eq!(run.failures.last().unwrap().line, 10);
}

#[test]
fn what_cannot_be_played_said_where_it_is() {
    let base =
        "module tb;\nreg [7:0] a = 0, b = 0;\nreg [1:0] op = 0;\nwire [7:0] y;\nwire zero;\n";
    let said = |body: &str| problems("mini_alu", &format!("{base}{body}endmodule\n"));
    assert_eq!(
        said("other u (.a(a));\n"),
        ["tb.v:6:1: only the design's top, `mini_alu`, can be placed in a testbench, not `other`"]
    );
    assert_eq!(
        said("mini_alu u (.a(a), .c(b));\n"),
        ["tb.v:6:10: `mini_alu` has no port `c`"]
    );
    assert_eq!(
        said("mini_alu u (.a(a), .y(a));\n"),
        ["tb.v:6:23: the output `y` goes to a wire, and `a` is not one"]
    );
    assert_eq!(
        said("initial nope = 1;\n"),
        ["tb.v:6:9: there is no variable `nope`"]
    );
    assert_eq!(
        said("initial y = 1;\n"),
        ["tb.v:6:9: `y` is a wire: give it a value with `assign`, or make it a `reg`"]
    );
    assert_eq!(
        said("initial fork #1 a = 1; join\n"),
        ["tb.v:6:9: `fork` is not taken in a testbench"]
    );
    assert_eq!(
        said("initial $readmemh(\"x.hex\", a);\n"),
        ["tb.v:6:9: `$readmemh` is not taken yet in a testbench"]
    );
    assert_eq!(
        said("initial #1.5 a = 1;\n"),
        ["tb.v:6:10: a delay of part of a time unit is not taken"]
    );
    // Verilog that does not read is said as the reader says it.
    assert_eq!(
        problems("mini_alu", "module tb; initial a = ; endmodule"),
        ["tb.v:1:24: expected a value, not `;`"]
    );
    assert_eq!(
        problems("mini_alu", "module mini_alu; endmodule"),
        ["tb.v:1:1: there is no testbench module here"]
    );
}

/// Every project of `tests/projects`, by its folder's name.
fn all_projects() -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(root().join("tests/projects"))
        .unwrap()
        .filter_map(|entry| entry.ok()?.file_name().into_string().ok())
        .collect();
    names.sort();
    names
}

#[test]
#[ignore = "needs Icarus Verilog"]
fn drawings_written_as_verilog_print_what_their_testbenches_printed() {
    for name in BOTH {
        let written = creda_schem::hdl::write(&project(name))
            .unwrap_or_else(|error| panic!("{name}: {error}"));
        let file = root().join("target").join(format!("{name}_drawn.v"));
        std::fs::write(&file, &written).unwrap();
        let bench = root().join("tests/designs").join(name).join("tb.v");
        let printed = icarus(&bench, &[file]);
        let expected =
            std::fs::read_to_string(root().join("tests/designs").join(name).join("expect.log"))
                .unwrap();
        assert_eq!(
            printed, expected,
            "{name}: the drawing written as Verilog, under its testbench"
        );
    }
}

#[test]
#[ignore = "needs Yosys"]
fn every_drawing_written_as_verilog_reads_in_yosys() {
    let mut read = 0;
    for name in all_projects() {
        let project = project(&name);
        let written =
            creda_schem::hdl::write(&project).unwrap_or_else(|error| panic!("{name}: {error}"));
        let file = root().join("target").join(format!("{name}_drawn.v"));
        std::fs::write(&file, &written).unwrap();
        let script = format!(
            "read_verilog -sv {}; hierarchy -check -top {}; proc; opt",
            file.display(),
            project.top
        );
        let run = std::process::Command::new("yosys")
            .args(["-q", "-p", &script])
            .output()
            .expect("yosys must be installed");
        assert!(
            run.status.success(),
            "{name}: Yosys did not read it:\n{}\n{written}",
            String::from_utf8_lossy(&run.stderr)
        );
        // And CReda's own reader, with nothing wrong.
        let again = creda_verilog::read_text("drawn.v", &written);
        assert!(again.problems.is_empty(), "{name}: {:?}", again.said());
        read += 1;
    }
    assert!(read >= 7);
}
