//! Designs behind the AXI4-Lite wrapper, simulated as the host will drive
//! them, against the same designs bare: a script of inputs written, steps
//! and outputs read, run four ways, under Icarus Verilog and under CReda's
//! own simulator, wrapped and bare. The wrapped design must give what the
//! bare one does at every read.
//!
//! These need Icarus Verilog, so a plain `cargo test` leaves them out;
//! `cargo xtask ci` runs them.

use std::path::{Path, PathBuf};
use std::process::Command;

use creda_core::elab::elaborate;
use creda_core::ir::Dir;
use creda_core::netlist::Netlist;
use creda_core::value::{Bit, Value};
use creda_fpga::{
    ID, Port, REG_CYCLES_LOW, REG_ID, REG_STATUS, REG_STEP, offsets, ports_of, wrapper,
};
use creda_sim::{Options, Sim};

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// The Verilog of a folder of `tests/designs`, testbenches left out.
fn sources(dir: &Path) -> Vec<(String, String)> {
    let mut found: Vec<PathBuf> = std::fs::read_dir(dir)
        .unwrap()
        .filter_map(|entry| Some(entry.ok()?.path()))
        .filter(|path| path.extension().is_some_and(|ext| ext == "v"))
        .filter(|path| {
            !path
                .file_stem()
                .unwrap()
                .to_str()
                .unwrap()
                .starts_with("tb")
        })
        .collect();
    found.sort();
    found
        .into_iter()
        .map(|path| {
            (
                path.file_name().unwrap().to_str().unwrap().to_owned(),
                std::fs::read_to_string(&path).unwrap(),
            )
        })
        .collect()
}

struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    }
}

/// What the host does: an input given words, the clock stepped, the
/// outputs read.
#[derive(Clone, Debug)]
enum Op {
    Write(String, Vec<u32>),
    Step(u32),
    Read,
}

/// A value as words, the lowest first, cut to a width.
fn words(width: u32, rng: &mut Rng) -> Vec<u32> {
    (0..width.div_ceil(32))
        .map(|at| {
            let bits = (width - at * 32).min(32);
            let word = rng.next() as u32;
            if bits == 32 {
                word
            } else {
                word & ((1 << bits) - 1)
            }
        })
        .collect()
}

/// A reset first (an input named so held a while), then inputs and steps
/// at random, the outputs read after each.
fn script(ports: &[Port], steps: usize, seed: u64) -> Vec<Op> {
    let mut rng = Rng(seed);
    let inputs: Vec<&Port> = ports
        .iter()
        .filter(|port| port.input && !port.clock)
        .collect();
    let resets: Vec<&Port> = inputs
        .iter()
        .copied()
        .filter(|port| {
            port.width == 1 && (port.name.contains("rst") || port.name.contains("reset"))
        })
        .collect();
    let low = |port: &Port| port.name.ends_with("_n");
    let mut ops = Vec::new();
    for port in &resets {
        ops.push(Op::Write(port.name.clone(), vec![u32::from(!low(port))]));
    }
    ops.push(Op::Step(2));
    ops.push(Op::Read);
    for port in &resets {
        ops.push(Op::Write(port.name.clone(), vec![u32::from(low(port))]));
    }
    ops.push(Op::Read);
    let free: Vec<&Port> = inputs
        .iter()
        .copied()
        .filter(|port| !resets.contains(port))
        .collect();
    for _ in 0..steps {
        match rng.next() % 10 {
            0..=5 if !free.is_empty() => {
                let port = free[(rng.next() % free.len() as u64) as usize];
                ops.push(Op::Write(port.name.clone(), words(port.width, &mut rng)));
                // Half the time a step straight after it, unread between.
                if rng.next().is_multiple_of(2) {
                    ops.push(Op::Step(1));
                }
            }
            _ => ops.push(Op::Step(1 + (rng.next() % 3) as u32)),
        }
        ops.push(Op::Read);
    }
    ops
}

/// Words, the lowest first, as a value of `width` bits.
fn value(width: u32, words: &[u32]) -> Value {
    Value::from_bits((0..width).map(|bit| {
        if words[(bit / 32) as usize] >> (bit % 32) & 1 == 1 {
            Bit::One
        } else {
            Bit::Zero
        }
    }))
}

fn literal(width: u32, words: &[u32]) -> String {
    let bits: String = (0..width)
        .rev()
        .map(|bit| {
            if words[(bit / 32) as usize] >> (bit % 32) & 1 == 1 {
                '1'
            } else {
                '0'
            }
        })
        .collect();
    format!("{width}'b{bits}")
}

// ---- Icarus ----

fn icarus(name: &str, files: &[PathBuf], bench: &str) -> Vec<String> {
    let out = root().join("target/fpga").join(name);
    std::fs::create_dir_all(&out).unwrap();
    let tb = out.join(format!("{name}_tb.v"));
    std::fs::write(&tb, bench).unwrap();
    let built = out.join(format!("{name}.vvp"));
    let compile = Command::new("iverilog")
        .args(["-g2012", "-o"])
        .arg(&built)
        .arg(&tb)
        .args(files)
        .output()
        .expect("iverilog must be installed");
    assert!(
        compile.status.success(),
        "{name}: {}",
        String::from_utf8_lossy(&compile.stderr)
    );
    let run = Command::new("vvp").arg("-n").arg(&built).output().unwrap();
    String::from_utf8_lossy(&run.stdout)
        .lines()
        .filter_map(|line| match line.strip_prefix("read ") {
            Some(read) => Some(read.to_owned()),
            None => {
                (line.starts_with("id ") || line.starts_with("cycles ")).then(|| line.to_owned())
            }
        })
        .collect()
}

/// The design bare: its inputs set, its clocks pulsed, its outputs shown.
fn icarus_bare(
    name: &str,
    top: &str,
    ports: &[Port],
    files: &[PathBuf],
    ops: &[Op],
) -> Vec<String> {
    let mut tb = String::from("`timescale 1ns/1ps\nmodule tb;\n");
    for port in ports {
        let kind = if port.input { "reg" } else { "wire" };
        let init = if port.input { " = 0" } else { "" };
        tb.push_str(&format!(
            "  {kind} [{}:0] {}{init};\n",
            port.width - 1,
            port.name
        ));
    }
    let conns: Vec<String> = ports
        .iter()
        .map(|port| format!(".{0}({0})", port.name))
        .collect();
    tb.push_str(&format!(
        "  {top} dut ({});\n  initial begin\n",
        conns.join(", ")
    ));
    let clocks: Vec<&Port> = ports.iter().filter(|port| port.clock).collect();
    let outputs: Vec<&Port> = ports.iter().filter(|port| !port.input).collect();
    for op in ops {
        match op {
            Op::Write(input, words) => {
                let port = ports.iter().find(|port| &port.name == input).unwrap();
                tb.push_str(&format!(
                    "    #1 {input} = {};\n",
                    literal(port.width, words)
                ));
            }
            Op::Step(count) => {
                // Every clock in the one instant, as the wrapper's one clock
                // drives them all.
                let up: Vec<String> = clocks
                    .iter()
                    .map(|clock| format!("{} = 1;", clock.name))
                    .collect();
                let down: Vec<String> = clocks
                    .iter()
                    .map(|clock| format!("{} = 0;", clock.name))
                    .collect();
                for _ in 0..*count {
                    tb.push_str(&format!("    #1 {}\n", up.join(" ")));
                    tb.push_str(&format!("    #1 {}\n", down.join(" ")));
                }
            }
            Op::Read => {
                let form = vec!["%b"; outputs.len()].join(" ");
                let names: Vec<&str> = outputs.iter().map(|port| port.name.as_str()).collect();
                tb.push_str(&format!(
                    "    #1 $display(\"read {form}\", {});\n",
                    names.join(", ")
                ));
            }
        }
    }
    tb.push_str("    $finish;\n  end\nendmodule\n");
    icarus(&format!("{name}_bare"), files, &tb)
}

/// The design wrapped, driven over AXI4-Lite as the host will.
fn icarus_wrapped(name: &str, ports: &[Port], files: &[PathBuf], ops: &[Op]) -> Vec<String> {
    let offsets = offsets(ports).unwrap();
    let mut tb = String::from(
        "`timescale 1ns/1ps\n\
         module tb;\n\
         \x20 reg clk = 0, rst_n = 0;\n\
         \x20 reg [31:0] awaddr = 0, wdata = 0, araddr = 0;\n\
         \x20 reg [3:0] wstrb = 4'hf;\n\
         \x20 reg awvalid = 0, wvalid = 0, arvalid = 0, bready = 1, rready = 1;\n\
         \x20 wire awready, wready, bvalid, arready, rvalid;\n\
         \x20 wire [1:0] bresp, rresp;\n\
         \x20 wire [31:0] rdata;\n\
         \x20 reg [31:0] got;\n\
         \x20 reg [31:0] w0, w1, w2, w3, w4, w5, w6, w7, w8, w9, w10, w11, w12, w13, w14, w15;\n\
         \x20 reg [511:0] whole;\n\
         \x20 always #5 clk = ~clk;\n\
         \x20 creda_axil dut (.clk(clk), .rst_n(rst_n), .awaddr(awaddr), .awvalid(awvalid), .awready(awready),\n\
         \x20   .wdata(wdata), .wstrb(wstrb), .wvalid(wvalid), .wready(wready), .bresp(bresp), .bvalid(bvalid), .bready(bready),\n\
         \x20   .araddr(araddr), .arvalid(arvalid), .arready(arready), .rdata(rdata), .rresp(rresp), .rvalid(rvalid), .rready(rready));\n\
         \x20 task write(input [31:0] a, input [31:0] d);\n\
         \x20   begin\n\
         \x20     @(negedge clk); awaddr = a; wdata = d; awvalid = 1; wvalid = 1;\n\
         \x20     while (!(awready && wready)) @(negedge clk);\n\
         \x20     @(posedge clk); #1 awvalid = 0; wvalid = 0;\n\
         \x20     @(negedge clk); while (!bvalid) @(negedge clk);\n\
         \x20     @(posedge clk); #1;\n\
         \x20   end\n\
         \x20 endtask\n\
         \x20 task read(input [31:0] a);\n\
         \x20   begin\n\
         \x20     @(negedge clk); araddr = a; arvalid = 1;\n\
         \x20     while (!arready) @(negedge clk);\n\
         \x20     @(posedge clk); #1 arvalid = 0;\n\
         \x20     @(negedge clk); while (!rvalid) @(negedge clk);\n\
         \x20     got = rdata;\n\
         \x20     @(posedge clk); #1;\n\
         \x20   end\n\
         \x20 endtask\n\
         \x20 initial begin\n\
         \x20   repeat (3) @(posedge clk);\n\
         \x20   #1 rst_n = 1;\n\
         \x20   read(0); $display(\"id %h\", got);\n",
    );
    let outputs: Vec<&Port> = ports.iter().filter(|port| !port.input).collect();
    for (at, op) in ops.iter().enumerate() {
        // A step straight after a write, without waiting: the wrapper holds
        // the step until the design has what was written.
        let stepping = matches!(ops.get(at + 1), Some(Op::Step(_)));
        match op {
            Op::Write(input, words) => {
                for (at, word) in words.iter().enumerate() {
                    tb.push_str(&format!(
                        "    write(32'h{:x}, 32'h{word:x});\n",
                        offsets[input] + 4 * at as u32
                    ));
                }
                // Until the design has it, and what it gives is taken.
                if !stepping {
                    tb.push_str(&format!(
                        "    got = 1; while (got != 0) begin read(32'h{REG_STATUS:x}); end\n"
                    ));
                }
            }
            Op::Step(count) => {
                tb.push_str(&format!(
                    "    write(32'h{REG_STEP:x}, {count});\n    got = 1; while (got != 0) begin read(32'h{REG_STATUS:x}); end\n"
                ));
            }
            Op::Read => {
                tb.push_str("    $write(\"read\");\n");
                for port in &outputs {
                    let parts: Vec<String> =
                        (0..port.words()).rev().map(|at| format!("w{at}")).collect();
                    for at in 0..port.words() {
                        tb.push_str(&format!(
                            "    read(32'h{:x}); w{at} = got;\n",
                            offsets[&port.name] + 4 * at
                        ));
                    }
                    let joined = format!("{{{}}}", parts.join(", "));
                    tb.push_str(&format!(
                        "    whole = {joined}; $write(\" %b\", whole[{}:0]);\n",
                        port.width - 1
                    ));
                }
                tb.push_str("    $write(\"\\n\");\n");
            }
        }
    }
    tb.push_str(&format!("    read(32'h{REG_CYCLES_LOW:x}); $display(\"cycles %0d\", got);\n    $finish;\n  end\nendmodule\n"));
    let out = icarus(&format!("{name}_wrapped"), files, &tb);
    out.into_iter()
        .map(|line| line.trim_start().to_owned())
        .collect()
}

// ---- CReda's simulator ----

struct Driven {
    netlist: Netlist,
    sim: Sim,
}

impl Driven {
    fn new(design: &creda_core::ir::Design) -> Driven {
        let netlist = elaborate(design).unwrap();
        let mut sim = Sim::new(&netlist, Options::default()).unwrap();
        for port in netlist.ports.iter().filter(|port| port.dir == Dir::In) {
            sim.poke(port.signal.unwrap(), Value::zeros(port.width));
        }
        sim.settle().unwrap();
        Driven { netlist, sim }
    }

    fn set(&mut self, name: &str, value: Value) {
        let port = self
            .netlist
            .ports
            .iter()
            .find(|port| port.name == name)
            .unwrap_or_else(|| panic!("no input {name}"));
        self.sim.poke(port.signal.unwrap(), value);
    }

    fn settle(&mut self) {
        self.sim.settle().unwrap();
    }

    fn get(&self, name: &str) -> Value {
        let net = self
            .netlist
            .nets
            .iter()
            .find(|net| net.name == name)
            .unwrap_or_else(|| panic!("no net {name}"));
        self.sim.read(&net.parts)
    }

    fn bit(&self, name: &str) -> bool {
        self.get(name).bit(0) == Bit::One
    }
}

fn creda_bare(design: &creda_core::ir::Design, ports: &[Port], ops: &[Op]) -> Vec<String> {
    let mut driven = Driven::new(design);
    let mut lines = Vec::new();
    for op in ops {
        match op {
            Op::Write(input, words) => {
                let port = ports.iter().find(|port| &port.name == input).unwrap();
                driven.set(input, value(port.width, words));
                driven.settle();
            }
            Op::Step(count) => {
                for _ in 0..*count {
                    for level in [1, 0] {
                        for clock in ports.iter().filter(|port| port.clock) {
                            driven.set(&clock.name, Value::from_u64(1, level));
                        }
                        driven.settle();
                    }
                }
            }
            Op::Read => {
                let shown: Vec<String> = ports
                    .iter()
                    .filter(|port| !port.input)
                    .map(|port| driven.get(&port.name).to_string())
                    .collect();
                lines.push(shown.join(" "));
            }
        }
    }
    lines
}

/// The wrapped design, its AXI4-Lite driven a half cycle at a time.
struct Host {
    driven: Driven,
}

impl Host {
    fn rise(&mut self) {
        self.driven.set("clk", Value::from_u64(1, 1));
        self.driven.settle();
    }

    fn fall(&mut self) {
        self.driven.set("clk", Value::zeros(1));
        self.driven.settle();
    }

    fn cycle(&mut self) {
        self.rise();
        self.fall();
    }

    fn write(&mut self, address: u32, data: u32) {
        self.driven
            .set("awaddr", Value::from_u64(32, u64::from(address)));
        self.driven
            .set("wdata", Value::from_u64(32, u64::from(data)));
        self.driven.set("awvalid", Value::from_u64(1, 1));
        self.driven.set("wvalid", Value::from_u64(1, 1));
        self.driven.settle();
        while !(self.driven.bit("awready") && self.driven.bit("wready")) {
            self.cycle();
        }
        self.rise();
        self.driven.set("awvalid", Value::zeros(1));
        self.driven.set("wvalid", Value::zeros(1));
        self.fall();
        while !self.driven.bit("bvalid") {
            self.cycle();
        }
        self.cycle();
    }

    fn read(&mut self, address: u32) -> Value {
        self.driven
            .set("araddr", Value::from_u64(32, u64::from(address)));
        self.driven.set("arvalid", Value::from_u64(1, 1));
        self.driven.settle();
        while !self.driven.bit("arready") {
            self.cycle();
        }
        self.rise();
        self.driven.set("arvalid", Value::zeros(1));
        self.fall();
        while !self.driven.bit("rvalid") {
            self.cycle();
        }
        let data = self.driven.get("rdata");
        self.cycle();
        data
    }
}

fn creda_wrapped(
    design: &creda_core::ir::Design,
    ports: &[Port],
    ops: &[Op],
) -> (Vec<String>, u32, u64) {
    let offsets = offsets(ports).unwrap();
    let mut host = Host {
        driven: Driven::new(design),
    };
    host.driven.set("wstrb", Value::from_u64(4, 0xf));
    host.driven.set("bready", Value::from_u64(1, 1));
    host.driven.set("rready", Value::from_u64(1, 1));
    for _ in 0..3 {
        host.cycle();
    }
    host.driven.set("rst_n", Value::from_u64(1, 1));
    host.driven.settle();
    let id = host.read(REG_ID).to_u64().unwrap() as u32;
    let mut lines = Vec::new();
    for (at, op) in ops.iter().enumerate() {
        // A step straight after a write, without waiting: the wrapper holds
        // the step until the design has what was written.
        let stepping = matches!(ops.get(at + 1), Some(Op::Step(_)));
        match op {
            Op::Write(input, words) => {
                for (at, word) in words.iter().enumerate() {
                    host.write(offsets[input] + 4 * at as u32, *word);
                }
                if !stepping {
                    while host.read(REG_STATUS).to_u64() != Some(0) {}
                }
            }
            Op::Step(count) => {
                host.write(REG_STEP, *count);
                while host.read(REG_STATUS).to_u64() != Some(0) {}
            }
            Op::Read => {
                let mut shown = Vec::new();
                for port in ports.iter().filter(|port| !port.input) {
                    let mut bits = Vec::new();
                    for at in 0..port.words() {
                        bits.extend(host.read(offsets[&port.name] + 4 * at).bits());
                    }
                    bits.truncate(port.width as usize);
                    shown.push(Value::from_bits(bits).to_string());
                }
                lines.push(shown.join(" "));
            }
        }
    }
    let cycles = host.read(REG_CYCLES_LOW).to_u64().unwrap();
    (lines, id, cycles)
}

/// Lines alike wherever both know a bit.
fn agree(a: &str, b: &str) -> bool {
    a.len() == b.len()
        && a.chars()
            .zip(b.chars())
            .all(|(x, y)| x == y || !matches!(x, '0' | '1') || !matches!(y, '0' | '1'))
}

fn check(name: &str, top: &str, steps: usize) {
    let dir = root().join("tests/designs").join(name);
    let sources = sources(&dir);
    let design = creda_synth::synthesize(&sources, Some(top))
        .unwrap_or_else(|problems| panic!("{name}: {}", problems.join("\n")));
    let ports = ports_of(&design).unwrap();
    let ops = script(&ports, steps, 11);
    let stepped: u64 = ops
        .iter()
        .map(|op| {
            if let Op::Step(count) = op {
                u64::from(*count)
            } else {
                0
            }
        })
        .sum();

    // The wrapper, written beside the design's files.
    let out = root().join("target/fpga").join(name);
    std::fs::create_dir_all(&out).unwrap();
    let wrapped = wrapper(top, &ports).unwrap();
    std::fs::write(out.join("creda_axil.v"), &wrapped).unwrap();
    let mut files: Vec<PathBuf> = sources.iter().map(|(file, _)| dir.join(file)).collect();
    let bare_files = files.clone();
    files.push(out.join("creda_axil.v"));

    let icarus_bare = icarus_bare(name, top, &ports, &bare_files, &ops);
    let icarus_wrapped = icarus_wrapped(name, &ports, &files, &ops);
    assert_eq!(
        icarus_wrapped.first().map(String::as_str),
        Some(format!("id {ID:08x}").as_str()),
        "{name}: the id"
    );
    assert_eq!(
        icarus_wrapped.last().map(String::as_str),
        Some(format!("cycles {stepped}").as_str()),
        "{name}: the cycles counted"
    );
    let icarus_wrapped: Vec<String> = icarus_wrapped[1..icarus_wrapped.len() - 1].to_vec();

    let mut all = sources.clone();
    all.push(("creda_axil.v".into(), wrapped));
    let wrapped_design = creda_synth::synthesize(&all, Some("creda_axil"))
        .unwrap_or_else(|problems| panic!("{name}: {}", problems.join("\n")));
    let creda_bare = creda_bare(&design, &ports, &ops);
    let (creda_wrapped, id, cycles) = creda_wrapped(&wrapped_design, &ports, &ops);
    assert_eq!(
        (id, cycles),
        (ID, stepped),
        "{name}: the id and the cycles, in CReda"
    );

    let reads = ops.iter().filter(|op| matches!(op, Op::Read)).count();
    for (what, lines) in [
        ("Icarus bare", &icarus_bare),
        ("Icarus wrapped", &icarus_wrapped),
        ("CReda wrapped", &creda_wrapped),
    ] {
        assert_eq!(lines.len(), reads, "{name}: {what}: reads");
    }
    for at in 0..reads {
        assert_eq!(
            icarus_wrapped[at], icarus_bare[at],
            "{name}: read {at}: Icarus, wrapped and bare"
        );
        assert_eq!(
            creda_wrapped[at], creda_bare[at],
            "{name}: read {at}: CReda, wrapped and bare"
        );
        assert!(
            agree(&creda_wrapped[at], &icarus_wrapped[at]),
            "{name}: read {at}: CReda {} and Icarus {}",
            creda_wrapped[at],
            icarus_wrapped[at]
        );
    }
    eprintln!(
        "{name}: {reads} reads, {stepped} cycles, the same wrapped and bare, in Icarus and in CReda"
    );
}

#[test]
#[ignore = "needs Icarus Verilog"]
fn designs_behind_axi4_lite_do_what_they_do_bare() {
    for (name, top, steps) in [
        ("counter", "counter", 120),
        ("alu", "alu", 80),
        ("regfile", "regfile", 120),
        ("fsm", "fsm", 120),
        ("two_clocks", "two_clocks", 120),
        ("memories", "memories", 120),
        ("wide", "wide", 60),
        ("detector", "detector", 120),
    ] {
        check(name, top, steps);
    }
}

#[test]
#[ignore = "needs Icarus Verilog"]
fn picorv32_behind_axi4_lite_does_what_it_does_bare() {
    check("picorv32", "picorv32", 80);
}

#[test]
fn the_map_says_where_each_port_is() {
    let design = creda_synth::synthesize(
        &[("t.v".into(), "module t (input clk, input [39:0] a, input b, output [69:0] y, output z); reg [69:0] r; always @(posedge clk) r <= {a, a[29:0]}; assign y = r; assign z = b; endmodule".into())],
        None,
    )
    .unwrap();
    let ports = ports_of(&design).unwrap();
    assert_eq!(
        ports
            .iter()
            .map(|port| (
                port.name.as_str(),
                port.width,
                port.input,
                port.clock,
                port.words()
            ))
            .collect::<Vec<_>>(),
        [
            ("clk", 1, true, true, 1),
            ("a", 40, true, false, 2),
            ("b", 1, true, false, 1),
            ("y", 70, false, false, 3),
            ("z", 1, false, false, 1)
        ]
    );
    let map = creda_fpga::map("t", &ports).unwrap();
    assert_eq!(map["id"], ID);
    assert_eq!(map["clocks"], serde_json::json!(["clk"]));
    assert_eq!(
        map["inputs"],
        serde_json::json!([{"name": "a", "width": 40, "offset": 0x100, "words": 2}, {"name": "b", "width": 1, "offset": 0x108, "words": 1}])
    );
    assert_eq!(
        map["outputs"],
        serde_json::json!([{"name": "y", "width": 70, "offset": 0x800, "words": 3}, {"name": "z", "width": 1, "offset": 0x80c, "words": 1}])
    );
    // Too many words is said, not cut.
    let many = vec![Port {
        name: "wide".into(),
        width: 32 * 500,
        input: true,
        clock: false,
    }];
    assert_eq!(
        offsets(&many).unwrap_err(),
        "the inputs take 500 words, more than the 448 there are room for"
    );
}

#[test]
fn the_id_reads_crda() {
    assert_eq!(ID.to_be_bytes(), *b"CRDA");
}
