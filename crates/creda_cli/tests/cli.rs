//! The `creda` binary end to end, on an inverter.

use std::fs;
use std::path::PathBuf;
use std::process::{Command, Output};

const INVERTER: &str = r#"{ "modules": { "inv": {
  "ports": {
    "a": { "direction": "input", "bits": [ 2 ] },
    "y": { "direction": "output", "bits": [ 3 ] }
  },
  "cells": { "n": {
    "hide_name": 0, "type": "$not",
    "parameters": { "A_SIGNED": "0", "A_WIDTH": "1", "Y_WIDTH": "1" },
    "port_directions": { "A": "input", "Y": "output" },
    "connections": { "A": [ 2 ], "Y": [ 3 ] }
  } },
  "netnames": {
    "a": { "hide_name": 0, "bits": [ 2 ] },
    "y": { "hide_name": 0, "bits": [ 3 ] }
  }
} } }"#;

/// A reference in which `y` is the inverse of `a`, except that the value
/// of `y` at time 20 is given by the caller.
fn reference(y_at_20: char) -> String {
    format!(
        "$timescale 1ns $end\n\
         $scope module tb $end\n$scope module dut $end\n\
         $var wire 1 ! a $end\n$var wire 1 \" y $end\n\
         $upscope $end\n$upscope $end\n$enddefinitions $end\n\
         #0\nx!\nx\"\n#10\n0!\n1\"\n#20\n1!\n{y_at_20}\"\n#30\nz!\nx\"\n"
    )
}

/// Writes the files for one test into their own directory.
fn files(test: &str, vcd: &str) -> (PathBuf, PathBuf) {
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(test);
    fs::create_dir_all(&dir).unwrap();
    let (netlist, reference) = (dir.join("inv.json"), dir.join("ref.vcd"));
    fs::write(&netlist, INVERTER).unwrap();
    fs::write(&reference, vcd).unwrap();
    (netlist, reference)
}

fn creda(args: &[&str]) -> (bool, String, String) {
    let Output {
        status,
        stdout,
        stderr,
    } = Command::new(env!("CARGO_BIN_EXE_creda"))
        .args(args)
        .output()
        .unwrap();
    let text = |bytes| String::from_utf8(bytes).unwrap();
    (status.success(), text(stdout), text(stderr))
}

#[test]
fn info_describes_the_design() {
    let (netlist, _) = files("info", &reference('0'));
    let (ok, stdout, _) = creda(&["info", netlist.to_str().unwrap()]);
    assert!(ok);
    assert!(stdout.contains("module: inv"), "{stdout}");
    assert!(
        stdout.contains("kernels: all 1 cells can be simulated"),
        "{stdout}"
    );

    let (ok, stdout, _) = creda(&["info", "--cells", netlist.to_str().unwrap()]);
    assert!(ok);
    assert_eq!(stdout, "$not 1\n");
}

#[test]
fn compare_accepts_a_matching_reference() {
    let (netlist, reference) = files("match", &reference('0'));
    let (ok, stdout, stderr) = creda(&[
        "compare",
        netlist.to_str().unwrap(),
        "--ref",
        reference.to_str().unwrap(),
    ]);
    assert!(ok, "{stderr}");
    assert!(
        stdout.starts_with("match: 2 signals at 4 instants, to time 30 1ns"),
        "{stdout}"
    );
}

#[test]
fn compare_reports_the_first_difference() {
    let (netlist, reference) = files("differ", &reference('1'));
    let (ok, _, stderr) = creda(&[
        "compare",
        netlist.to_str().unwrap(),
        "--ref",
        reference.to_str().unwrap(),
    ]);
    assert!(!ok);
    for wanted in [
        "at time 20, signals that differ: 1",
        "  y\n",
        "reference: 1'b1",
        "creda:     1'b0",
        "driven by: $not cell `n`",
        "after 2 matching instants",
    ] {
        assert!(stderr.contains(wanted), "missing `{wanted}` in:\n{stderr}");
    }
}

#[test]
fn compare_explains_a_wrong_scope() {
    let (netlist, reference) = files("scope", &reference('0'));
    let args = [
        "compare",
        netlist.to_str().unwrap(),
        "--ref",
        reference.to_str().unwrap(),
    ];
    let (ok, _, stderr) = creda(&[&args[..], &["--scope", "tb.other"]].concat());
    assert!(!ok);
    assert!(
        stderr.contains("no signal `tb.other.a` for input `a`; is --scope right?"),
        "{stderr}"
    );
}

#[test]
fn sim_writes_waveforms_that_compare_accepts() {
    let (netlist, reference) = files("sim", &reference('0'));
    let waves = netlist.with_file_name("out.vcd");
    let (ok, stdout, stderr) = creda(&[
        "sim",
        netlist.to_str().unwrap(),
        "--ref",
        reference.to_str().unwrap(),
        "--vcd",
        waves.to_str().unwrap(),
    ]);
    assert!(ok, "{stderr}");
    assert!(stdout.starts_with("simulated 4 instants"), "{stdout}");
    let written = fs::read_to_string(&waves).unwrap();
    assert!(written.contains("$scope module inv $end"), "{written}");

    // What creda wrote is itself a reference creda agrees with.
    let args = [
        "compare",
        netlist.to_str().unwrap(),
        "--ref",
        waves.to_str().unwrap(),
        "--scope",
        "inv",
    ];
    let (ok, _, stderr) = creda(&args);
    assert!(ok, "{stderr}");
}

#[test]
fn unit_delay_moves_the_output_one_unit_later() {
    let (netlist, reference) = files("unit", &reference('0'));
    let waves = netlist.with_file_name("unit.vcd");
    let (ok, _, stderr) = creda(&[
        "sim",
        netlist.to_str().unwrap(),
        "--ref",
        reference.to_str().unwrap(),
        "--delay",
        "unit",
        "--vcd",
        waves.to_str().unwrap(),
    ]);
    assert!(ok, "{stderr}");
    let written = fs::read_to_string(&waves).unwrap();
    // The input changes at 10 and 20; the output follows at 11 and 21.
    for time in ["#10\n", "#11\n", "#20\n", "#21\n"] {
        assert!(written.contains(time), "missing {time:?} in:\n{written}");
    }
}

#[test]
fn power_up_lists_no_state_for_pure_logic() {
    let (netlist, _) = files("power", &reference('0'));
    let (ok, stdout, _) = creda(&["power-up", netlist.to_str().unwrap(), "--powerup", "zero"]);
    assert!(ok);
    assert!(
        stdout.contains("module power_up;") && stdout.contains("endmodule"),
        "{stdout}"
    );
    assert!(!stdout.contains(".Q"), "{stdout}");
}

const TOGGLE: &str = r#"Module(
  name: "toggle",
  params: [],
  ports: [
    Port(id: "p_clk", name: "clk", dir: In, width: 1),
    Port(id: "p_q", name: "q", dir: Out, width: 1),
  ],
  instances: [
    Inst(id: "u_inv", name: "inv", of: "not", params: {}, conn: {"A": "p_q", "Y": "n_d"}),
    Inst(id: "u_reg", name: "state", of: "reg", params: {}, conn: {"CLK": "p_clk", "D": "n_d", "Q": "p_q"}),
  ],
  nets: [
    Net(id: "n_d", name: "d", width: 1),
  ],
  geometry: Geometry(
    places: [],
    wires: [],
  ),
)
"#;

/// A project folder with one module, `toggle`, holding `module_text`.
fn project_dir(test: &str, module_text: &str) -> PathBuf {
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(test);
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(dir.join("modules")).unwrap();
    fs::write(
        dir.join("creda.toml"),
        "name = \"demo\"\ntop = \"toggle\"\nformat = 1\n",
    )
    .unwrap();
    fs::write(dir.join("modules/toggle.ron"), module_text).unwrap();
    dir
}

#[test]
fn a_project_folder_is_checked_and_described() {
    let dir = project_dir("project_ok", TOGGLE);
    let path = dir.to_str().unwrap();
    let (ok, stdout, stderr) = creda(&["check", path]);
    assert!(ok, "{stderr}");
    assert_eq!(
        stdout,
        "ok: project `demo`, top `toggle`: 1 modules with 2 instances, 2 cells to simulate\n"
    );
    assert!(creda(&["fmt", "--check", path]).0);

    // The other commands take the folder where they take a netlist.
    let (ok, stdout, _) = creda(&["info", "--cells", path]);
    assert!(ok);
    assert_eq!(stdout, "$dff 1\n$not 1\n");
}

#[test]
fn check_says_what_is_wrong_with_a_project() {
    let wide = TOGGLE.replace(r#"name: "d", width: 1"#, r#"name: "d", width: 2"#);
    let (ok, _, stderr) = creda(&[
        "check",
        project_dir("project_width", &wide).to_str().unwrap(),
    ]);
    assert!(!ok);
    assert!(
        stderr.contains("module `toggle`: instance `inv`: pin `Y` is 1 bits wide and `d` is 2"),
        "{stderr}"
    );

    let twice = TOGGLE.replace(r#"id: "u_reg""#, r#"id: "u_inv""#);
    let (ok, _, stderr) = creda(&[
        "check",
        project_dir("project_ids", &twice).to_str().unwrap(),
    ]);
    assert!(!ok);
    assert!(
        stderr.contains("module `toggle`: the ID `u_inv` is used more than once"),
        "{stderr}"
    );
    assert!(stderr.contains("1 problems"), "{stderr}");

    let broken = TOGGLE.replace("dir: Out", "dir: Outward");
    let (ok, _, stderr) = creda(&[
        "check",
        project_dir("project_syntax", &broken).to_str().unwrap(),
    ]);
    assert!(!ok);
    assert!(
        stderr.contains("modules/toggle.ron: 6:") && stderr.contains("Outward"),
        "{stderr}"
    );
}

#[test]
fn fmt_rewrites_a_file_as_creda_writes_it() {
    // The same module with a comment, other spacing, and records out of order.
    let untidy = TOGGLE
        .replace("Module(\n", "// drawn by hand\nModule(\n")
        .replace(
            r#"    Port(id: "p_q", name: "q", dir: Out, width: 1),"#,
            r#"    Port( id:"p_q",name:"q",  dir:Out, width:1 ),"#,
        )
        .replace("params: [],\n", "");
    let dir = project_dir("project_fmt", &untidy);
    let path = dir.to_str().unwrap();

    let (ok, stdout, _) = creda(&["check", path]);
    assert!(ok);
    assert!(
        stdout.contains("note: modules/toggle.ron has comments, which a save does not keep"),
        "{stdout}"
    );
    let (ok, _, stderr) = creda(&["fmt", "--check", path]);
    assert!(!ok);
    assert!(
        stderr.contains("not as creda writes them: modules/toggle.ron"),
        "{stderr}"
    );

    let (ok, stdout, _) = creda(&["fmt", path]);
    assert!(ok);
    assert!(
        stdout.contains("rewrote") && stdout.contains("toggle.ron"),
        "{stdout}"
    );
    assert_eq!(
        fs::read_to_string(dir.join("modules/toggle.ron")).unwrap(),
        TOGGLE
    );
    assert!(creda(&["fmt", "--check", path]).0);
}

/// A module that is a state machine: two states taking turns.
const TOGGLE_FSM: &str = r#"Module(
  name: "toggle",
  params: [],
  ports: [
    Port(id: "p_clk", name: "clk", dir: In, width: 1),
    Port(id: "p_q", name: "q", dir: Out, width: 1),
  ],
  instances: [],
  nets: [],
  fsm: Fsm(
    clock: "p_clk",
    start: "s_off",
    states: [
      State(id: "s_off", name: "off", x: 4, y: 4),
      State(id: "s_on", name: "on", x: 12, y: 4, outputs: {"p_q": "1"}),
    ],
    transitions: [
      Transition(id: "t_a", from: "s_off", to: "s_on"),
      Transition(id: "t_b", from: "s_on", to: "s_off"),
    ],
  ),
  geometry: Geometry(
    places: [],
    wires: [],
  ),
)
"#;

#[test]
fn a_state_machine_is_kept_in_format_6_and_checked() {
    let dir = project_dir("project_fsm", TOGGLE_FSM);
    let path = dir.to_str().unwrap();
    // Written as format 1, it is format 6 once tidied.
    let (ok, _, stderr) = creda(&["fmt", "--check", path]);
    assert!(!ok);
    assert!(stderr.contains("creda.toml"), "{stderr}");
    assert!(creda(&["fmt", path]).0);
    assert!(
        fs::read_to_string(dir.join("creda.toml"))
            .unwrap()
            .contains("format = 6")
    );
    assert_eq!(
        fs::read_to_string(dir.join("modules/toggle.ron")).unwrap(),
        TOGGLE_FSM
    );
    let (ok, stdout, stderr) = creda(&["check", path]);
    assert!(ok, "{stderr}");
    assert!(
        stdout.starts_with("ok: project `demo`, top `toggle`"),
        "{stdout}"
    );
    // It is not a drawing of blocks, and is not laid out as one.
    let (ok, stdout, _) = creda(&["lay-out", path]);
    assert!(ok);
    assert_eq!(stdout, "0 modules drawn\n");
    assert_eq!(
        fs::read_to_string(dir.join("modules/toggle.ron")).unwrap(),
        TOGGLE_FSM
    );
}

/// The repository's counter project, as `creda play` takes it.
fn counter_project() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../tests/projects/counter")
}

#[test]
fn play_runs_a_testbench_in_verilog() {
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("play_testbench");
    fs::create_dir_all(&dir).unwrap();
    let bench = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../tests/designs/counter/tb.v");
    let vcd = dir.join("counter.vcd");
    let plusarg = format!("+vcd={}", vcd.display());
    let project = counter_project();
    let (ok, out, err) = creda(&[
        "play",
        project.to_str().unwrap(),
        bench.to_str().unwrap(),
        "--plusarg",
        &plusarg,
    ]);
    assert!(ok, "{err}");
    let expected = fs::read_to_string(
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../tests/designs/counter/expect.log"),
    )
    .unwrap();
    assert_eq!(out, expected);
    assert!(
        err.ends_with("passed, to `$finish` at time 2610\n"),
        "{err}"
    );
    // The waveform its `$dumpfile` named, of the top, to the end.
    let written = fs::read_to_string(&vcd).unwrap();
    assert!(written.contains("$scope module counter $end"));
    assert!(written.ends_with("#2610\n"));

    // One that fails says where and when, and exits with failure.
    let failing = dir.join("failing.v");
    fs::write(
        &failing,
        "module tb;\nreg clk = 0, rst = 1, en = 0;\nwire [7:0] q;\nalways #5 clk = ~clk;\n\
         counter dut (.clk(clk), .rst(rst), .en(en), .q(q));\n\
         initial begin\n  #20 if (q !== 8'd1) $error(\"q is %0d\", q);\n  $finish;\nend\nendmodule\n",
    )
    .unwrap();
    let (ok, out, err) = creda(&["play", project.to_str().unwrap(), failing.to_str().unwrap()]);
    assert!(!ok);
    assert_eq!(out, "ERROR: q is 0\n");
    assert!(err.contains("failing.v:7: at time 20: q is 0"), "{err}");
}

#[test]
fn verilog_writes_the_drawing() {
    let project = counter_project();
    let (ok, out, err) = creda(&["verilog", project.to_str().unwrap()]);
    assert!(ok, "{err}");
    assert!(
        out.contains("module counter #(parameter WIDTH = 8) (\n"),
        "{out}"
    );
    // Its register a module of its own, the counter an instance of it.
    assert!(out.contains("  always @(posedge CLK)\n"), "{out}");
    assert!(
        out.contains("  creda_reg #(.WIDTH(WIDTH), .RESET_VALUE(0)) count (\n"),
        "{out}"
    );
    let file = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("counter_written.v");
    let (ok, written, err) = creda(&[
        "verilog",
        project.to_str().unwrap(),
        "--out",
        file.to_str().unwrap(),
    ]);
    assert!(ok && written.is_empty(), "{err}");
    assert_eq!(fs::read_to_string(&file).unwrap(), out);
}

#[test]
fn verilog_is_read_without_yosys() {
    let (_, reference) = files("verilog_read", &reference('0'));
    let dir = reference.parent().unwrap().to_owned();
    let design = dir.join("inv.v");
    fs::write(
        &design,
        "module inv (input a, output y);\n  assign y = ~a;\n endmodule\n",
    )
    .unwrap();
    let (ok, out, err) = creda(&["info", design.to_str().unwrap()]);
    assert!(ok, "{err}");
    assert!(out.contains("inv"), "{out}");
    let (ok, out, err) = creda(&[
        "compare",
        design.to_str().unwrap(),
        "--ref",
        reference.to_str().unwrap(),
    ]);
    assert!(ok, "{out}{err}");
    // A block on an edge: the flop Yosys would make.
    let counter = dir.join("count.v");
    fs::write(&counter, "module count (input clk, input rst, input en, output reg [3:0] q);\n  always @(posedge clk) if (rst) q <= 0; else if (en) q <= q + 1;\nendmodule\n").unwrap();
    let (ok, out, err) = creda(&["info", counter.to_str().unwrap()]);
    assert!(ok, "{err}");
    assert!(out.contains("$sdffe"), "{out}");
    // Verilog that cannot be read says where.
    let broken = dir.join("broken.v");
    fs::write(
        &broken,
        "module inv (input a, output y);\n  assign y = ;\nendmodule\n",
    )
    .unwrap();
    let (ok, _, err) = creda(&["info", broken.to_str().unwrap()]);
    assert!(!ok);
    assert!(
        err.contains("broken.v:2:14: expected a value, not `;`"),
        "{err}"
    );
}

#[test]
fn a_design_is_put_behind_axi4_lite() {
    let (_, reference) = files("axil", &reference('0'));
    let dir = reference.parent().unwrap().to_owned();
    let design = dir.join("count.v");
    fs::write(&design, "module count (input clk, input rst, input [39:0] d, output reg [39:0] q);\n  always @(posedge clk) if (rst) q <= 0; else q <= q + d;\nendmodule\n").unwrap();
    let out = dir.join("axil");
    let (ok, said, err) = creda(&[
        "axil",
        design.to_str().unwrap(),
        "--out",
        out.to_str().unwrap(),
    ]);
    assert!(ok, "{err}");
    assert!(
        said.contains("`count` behind AXI4-Lite: 2 inputs, 1 outputs, clocked by clk"),
        "{said}"
    );
    let wrapper = fs::read_to_string(out.join("creda_axil.v")).unwrap();
    assert!(
        wrapper.contains("module creda_axil") && wrapper.contains("count dut ("),
        "{wrapper}"
    );
    let map: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(out.join("map.json")).unwrap()).unwrap();
    assert_eq!(
        map["inputs"][1],
        serde_json::json!({"name": "d", "width": 40, "offset": 0x104, "words": 2})
    );
    assert_eq!(map["outputs"][0]["offset"], 0x800);
    // Verilog that does not read: said where.
    let broken = dir.join("broken.v");
    fs::write(&broken, "module b (input a);\n  assign = a;\nendmodule\n").unwrap();
    let (ok, _, err) = creda(&[
        "axil",
        broken.to_str().unwrap(),
        "--out",
        out.to_str().unwrap(),
    ]);
    assert!(!ok && err.contains("broken.v:2:10"), "{err}");
}

#[test]
fn a_design_stands_in_for_the_fpga() {
    use std::io::BufReader;
    use std::process::Stdio;
    let (_, reference) = files("fpga-serve", &reference('0'));
    let dir = reference.parent().unwrap().to_owned();
    let design = dir.join("count.v");
    let source = "module count (input clk, input rst, input [39:0] d, output reg [39:0] q);\n  always @(posedge clk) if (rst) q <= 0; else q <= q + d;\nendmodule\n";
    fs::write(&design, source).unwrap();
    let mut child = Command::new(env!("CARGO_BIN_EXE_creda"))
        .args(["fpga", "serve", design.to_str().unwrap()])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let bus = creda_fpga::drive::LineBus {
        to: child.stdin.take().unwrap(),
        from: BufReader::new(child.stdout.take().unwrap()),
    };
    let map = creda_fpga::stand::Stand::new(&[("count.v".to_owned(), source.to_owned())], None)
        .unwrap()
        .map;
    let mut device = creda_fpga::drive::Device::new(bus, &map).unwrap();
    let words = |text: &str| creda_fpga::drive::words_of(40, text).unwrap();
    device.io(&[("rst".into(), vec![1])], 1).unwrap();
    let reading = device
        .io(
            &[
                ("rst".into(), vec![0]),
                ("d".into(), words("0x40_0000_0001")),
            ],
            3,
        )
        .unwrap();
    assert_eq!(reading.outputs, [("q".to_owned(), words("0xc0_0000_0003"))]);
    assert_eq!(reading.cycles, 4);
    drop(device);
    assert!(
        child.wait().unwrap().success(),
        "it ends when its input does"
    );
    // Verilog that does not read: said, nothing served.
    fs::write(&design, "module count (;\n").unwrap();
    let (ok, _, err) = creda(&["fpga", "serve", design.to_str().unwrap()]);
    assert!(!ok && err.contains("count.v:1:"), "{err}");
}

#[test]
fn a_run_is_replayed_on_the_stand_in_and_compared() {
    let (_, reference) = files("fpga-compare", &reference('0'));
    let dir = reference.parent().unwrap().to_owned();
    let design = dir.join("t.v");
    fs::write(
        &design,
        "module t (input clk, input a, output reg q); always @(posedge clk) q <= a; endmodule\n",
    )
    .unwrap();
    // The run as the page writes it: a rises at 10, q follows.
    let run = "$timescale 1ns $end\n$scope module t $end\n$var wire 1 ! clk $end\n$var wire 1 \" a $end\n$var wire 1 # q $end\n$upscope $end\n$enddefinitions $end\n#0\n0!\n1\"\nx#\n#10\n1!\n#15\n0!\n1#\n0\"\n#20\n1!\n#25\n0!\n0#\n#30\n1!\n";
    let vcd = dir.join("run.vcd");
    fs::write(&vcd, run).unwrap();
    let both = dir.join("both.vcd");
    let (ok, said, err) = creda(&[
        "fpga",
        "compare",
        design.to_str().unwrap(),
        "--vcd",
        vcd.to_str().unwrap(),
        "--out",
        both.to_str().unwrap(),
    ]);
    assert!(ok, "{err}");
    assert!(
        said.ends_with(
            "3 cycles of `t` by `clk`, 2 bits the simulation knew: the same on the FPGA\n"
        ),
        "{said}"
    );
    assert!(
        fs::read_to_string(&both)
            .unwrap()
            .contains("$scope module fpga $end")
    );
    // A run that says q is 1 at the end, where the design gives 0.
    fs::write(&vcd, run.replace("#25\n0!\n0#\n", "#25\n0!\n")).unwrap();
    let (ok, said, err) = creda(&[
        "fpga",
        "compare",
        design.to_str().unwrap(),
        "--vcd",
        vcd.to_str().unwrap(),
    ]);
    assert!(!ok);
    assert_eq!(
        said,
        "cycle 2 (time 30): `q` is 1 in the simulation, 0 on the FPGA\n"
    );
    assert!(err.contains("1 of 3 cycles differ"), "{err}");
}
