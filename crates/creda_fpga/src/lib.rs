//! A design made ready for an FPGA on AWS: behind AXI4-Lite, as the
//! custom logic in AWS's shell reaches the host (its OCL port).
//!
//! [`wrapper`] writes `creda_axil`, a module of plain Verilog around the
//! design's top: each input a register the host writes, each output one it
//! reads, at fixed addresses, a port wider than 32 bits over several
//! words; the design's clock stepped a cycle at a time, or run, by
//! registers, with a count of its cycles. [`map`] says where everything
//! is, for the host's side and the page.
//!
//! The design's clock is a pulse at the fall of the shell's clock, let
//! through for each cycle stepped or run: the host's writes change the
//! inputs at the rise, so the design never takes an input in the same
//! instant it changes, in the FPGA or in any simulator. In the FPGA
//! (`CREDA_FPGA` defined) the gate is a `BUFGCE`; in simulation, a latch
//! and an AND, as such a gate is drawn.

pub mod cl;
pub mod compare;
pub mod drive;
pub mod stand;

use std::collections::{HashMap, HashSet};

use creda_core::ir::{BitRef, Design, Dir};
use serde_json::{Value, json};

/// `CRDA`, read at offset 0: the wrapper is there.
pub const ID: u32 = 0x4352_4441;
/// The wrapper's own registers, by byte offset.
pub const REG_ID: u32 = 0x000;
pub const REG_INFO: u32 = 0x004;
pub const REG_CONTROL: u32 = 0x008;
pub const REG_STEP: u32 = 0x00c;
pub const REG_CYCLES_LOW: u32 = 0x010;
pub const REG_CYCLES_HIGH: u32 = 0x014;
pub const REG_STATUS: u32 = 0x018;
/// The design takes a clock edge at most once in this many cycles of the
/// shell's clock: at phase 0. The host's inputs reach it at phase
/// [`STAGE`], its outputs are taken for reading at phase [`SAMPLE`], so
/// every path into, out of and through it has at least 8 cycles, which
/// the constraints written for the build say.
pub const PACE: u32 = 16;
pub const STAGE: u32 = 4;
pub const SAMPLE: u32 = 12;
/// Where the inputs' words begin, and the outputs'.
pub const INPUTS: u32 = 0x100;
pub const OUTPUTS: u32 = 0x800;
/// The end of the outputs' words: 4 kB in all.
pub const END: u32 = 0x1000;

/// A port of the top module.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Port {
    pub name: String,
    pub width: u32,
    pub input: bool,
    /// An input that clocks the design: driven by the wrapper's clock,
    /// not by a register.
    pub clock: bool,
}

impl Port {
    /// How many 32-bit words it takes.
    pub fn words(&self) -> u32 {
        self.width.div_ceil(32)
    }
}

/// The top module's ports, each clock found: an input that reaches a
/// flop's or a memory's clock, through the modules placed.
pub fn ports_of(design: &Design) -> Result<Vec<Port>, String> {
    let top = &design.modules[design.top];
    let clocks = clocks_of(design, &top.name);
    top.ports
        .iter()
        .map(|port| match port.dir {
            Dir::InOut => Err(format!(
                "`{}` is an inout: a design for the FPGA has inputs and outputs",
                port.name
            )),
            dir => Ok(Port {
                name: port.name.clone(),
                width: port.bits.len() as u32,
                input: dir == Dir::In,
                clock: dir == Dir::In && clocks.contains(&port.name),
            }),
        })
        .collect()
}

/// The ports of `module` that reach a clock.
fn clocks_of(design: &Design, module: &str) -> HashSet<String> {
    let Some(module) = design.modules.iter().find(|each| each.name == module) else {
        return HashSet::new();
    };
    let mut found: HashSet<BitRef> = HashSet::new();
    for cell in &module.instances {
        if cell.kind.starts_with('$') {
            for conn in cell
                .conns
                .iter()
                .filter(|conn| matches!(conn.port.as_str(), "CLK" | "WR_CLK" | "RD_CLK"))
            {
                found.extend(conn.bits.iter().copied());
            }
            continue;
        }
        let inner = clocks_of(design, &cell.kind);
        for conn in cell.conns.iter().filter(|conn| inner.contains(&conn.port)) {
            found.extend(conn.bits.iter().copied());
        }
    }
    module
        .ports
        .iter()
        .filter(|port| port.bits.iter().any(|bit| found.contains(bit)))
        .map(|port| port.name.clone())
        .collect()
}

/// Where each port's words are: the byte offset of its first.
pub fn offsets(ports: &[Port]) -> Result<HashMap<String, u32>, String> {
    let mut offsets = HashMap::new();
    let (mut input, mut output) = (INPUTS, OUTPUTS);
    for port in ports.iter().filter(|port| !port.clock) {
        let at = if port.input { &mut input } else { &mut output };
        offsets.insert(port.name.clone(), *at);
        *at += 4 * port.words();
    }
    if input > OUTPUTS {
        return Err(format!(
            "the inputs take {} words, more than the {} there are room for",
            (input - INPUTS) / 4,
            (OUTPUTS - INPUTS) / 4
        ));
    }
    if output > END {
        return Err(format!(
            "the outputs take {} words, more than the {} there are room for",
            (output - OUTPUTS) / 4,
            (END - OUTPUTS) / 4
        ));
    }
    Ok(offsets)
}

/// Where everything is, as JSON: the wrapper's registers, and each port's
/// offset, width and words.
pub fn map(top: &str, ports: &[Port]) -> Result<Value, String> {
    let offsets = offsets(ports)?;
    let port = |port: &Port| json!({"name": port.name, "width": port.width, "offset": offsets[&port.name], "words": port.words()});
    Ok(json!({
        "top": top,
        "id": ID,
        "registers": {
            "id": REG_ID,
            "info": REG_INFO,
            "control": REG_CONTROL,
            "step": REG_STEP,
            "cycles_low": REG_CYCLES_LOW,
            "cycles_high": REG_CYCLES_HIGH,
            "status": REG_STATUS,
        },
        "inputs": ports.iter().filter(|each| each.input && !each.clock).map(port).collect::<Vec<_>>(),
        "outputs": ports.iter().filter(|each| !each.input).map(port).collect::<Vec<_>>(),
        "clocks": ports.iter().filter(|each| each.clock).map(|each| each.name.clone()).collect::<Vec<_>>(),
    }))
}

/// A name as Verilog takes it.
fn name(name: &str) -> String {
    let plain = !name.is_empty()
        && !name.starts_with(|c: char| c.is_ascii_digit())
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '$');
    if plain {
        name.to_owned()
    } else {
        format!("\\{name} ")
    }
}

/// The bits `[high:low]` of a word of a port, `low` its first bit.
fn slice(port: &Port, word: u32) -> (u32, u32) {
    let low = word * 32;
    (low, (low + 31).min(port.width - 1))
}

/// `creda_axil`: the design's top behind AXI4-Lite. See the crate's words.
pub fn wrapper(top: &str, ports: &[Port]) -> Result<String, String> {
    let offsets = offsets(ports)?;
    let inputs: Vec<&Port> = ports
        .iter()
        .filter(|port| port.input && !port.clock)
        .collect();
    let outputs: Vec<&Port> = ports.iter().filter(|port| !port.input).collect();
    let in_words: u32 = inputs.iter().map(|port| port.words()).sum();
    let out_words: u32 = outputs.iter().map(|port| port.words()).sum();
    let word = |offset: u32| format!("10'd{}", offset / 4);
    let mut v = String::new();
    v.push_str(&format!(
        "// Written by CReda: `{top}` behind AXI4-Lite, as the custom logic in AWS's\n\
         // shell is reached by the host. The map of its registers is beside it.\n\
         //\n\
         // 0x000 id \"CRDA\", 0x004 the inputs' and outputs' words, 0x008 control\n\
         // (bit 0: run), 0x00c step (cycles still to go), 0x010 and 0x014 the cycles\n\
         // run, 0x018 status (bit 0: busy, until the design has what was written\n\
         // and the outputs are what it gives); the inputs' words from 0x100, the\n\
         // outputs' from 0x800.\n\
         module creda_axil (\n\
         \x20 input             clk,\n\
         \x20 input             rst_n,\n\
         \x20 input      [31:0] awaddr,\n\
         \x20 input             awvalid,\n\
         \x20 output            awready,\n\
         \x20 input      [31:0] wdata,\n\
         \x20 input      [3:0]  wstrb,\n\
         \x20 input             wvalid,\n\
         \x20 output            wready,\n\
         \x20 output     [1:0]  bresp,\n\
         \x20 output reg        bvalid,\n\
         \x20 input             bready,\n\
         \x20 input      [31:0] araddr,\n\
         \x20 input             arvalid,\n\
         \x20 output            arready,\n\
         \x20 output reg [31:0] rdata,\n\
         \x20 output     [1:0]  rresp,\n\
         \x20 output reg        rvalid,\n\
         \x20 input             rready\n\
         );\n"
    ));
    v.push_str("  // The inputs, as the host wrote them, and as the design has them.\n");
    for port in &inputs {
        v.push_str(&format!(
            "  reg [{0}:0] in_{1};\n  reg [{0}:0] staged_{1};\n",
            port.width - 1,
            port.name
        ));
    }
    v.push_str("  // What the design gives, and what was taken of it for reading.\n");
    for port in &outputs {
        v.push_str(&format!(
            "  wire [{0}:0] out_{1};\n  reg [{0}:0] held_{1};\n",
            port.width - 1,
            port.name
        ));
    }
    v.push_str(
        "\n  // The design's clock: an edge at the fall of clk at phase 0 of 16,\n\
         \x20 // while it runs or steps and has what was written; inputs given it\n\
         \x20 // at phase 4, outputs taken at 12.\n\
         \x20 reg         run;\n\
         \x20 reg  [31:0] remaining;\n\
         \x20 reg  [63:0] cycles;\n\
         \x20 reg  [3:0]  phase;\n\
         \x20 reg         dirty;\n\
         \x20 reg         fresh;\n\
         \x20 wire        ce = (run || remaining != 32'd0) && phase == 4'd0 && !dirty;\n\
         \x20 wire        dclk;\n\
         `ifdef CREDA_FPGA\n\
         \x20 BUFGCE #(.CE_TYPE(\"SYNC\"), .IS_I_INVERTED(1'b1)) gate (.I(clk), .CE(ce), .O(dclk));\n\
         `else\n\
         \x20 reg ce_held;\n\
         \x20 always @* if (clk) ce_held = ce;\n\
         \x20 assign dclk = ~clk & ce_held;\n\
         `endif\n\n",
    );
    // The design.
    let conns: Vec<String> = ports
        .iter()
        .map(|port| {
            let what = match (port.input, port.clock) {
                (true, true) => "dclk".to_owned(),
                (true, false) => format!("staged_{}", port.name),
                (false, _) => format!("out_{}", port.name),
            };
            format!("    .{}({what})", name(&port.name).trim_end())
        })
        .collect();
    v.push_str(&format!(
        "  {} dut (\n{}\n  );\n\n",
        name(top).trim_end(),
        conns.join(",\n")
    ));
    // Writes.
    v.push_str(
        "  // A write: an address and its data, taken together.\n\
         \x20 assign awready = !bvalid;\n\
         \x20 assign wready = !bvalid;\n\
         \x20 assign bresp = 2'b00;\n\
         \x20 wire write = awvalid && wvalid && !bvalid;\n\
         \x20 always @(posedge clk)\n\
         \x20   if (!rst_n) begin\n\
         \x20     bvalid <= 1'b0;\n\
         \x20     run <= 1'b0;\n\
         \x20     remaining <= 32'd0;\n\
         \x20     cycles <= 64'd0;\n\
         \x20     phase <= 4'd0;\n\
         \x20     dirty <= 1'b1;\n\
         \x20     fresh <= 1'b0;\n",
    );
    for port in &inputs {
        v.push_str(&format!("      in_{} <= {}'d0;\n", port.name, port.width));
    }
    v.push_str(&format!(
        "    end else begin\n\
         \x20     if (write) bvalid <= 1'b1;\n\
         \x20     else if (bvalid && bready) bvalid <= 1'b0;\n\
         \x20     if (ce) cycles <= cycles + 64'd1;\n\
         \x20     if (write && awaddr[11:2] == {step}) remaining <= wdata;\n\
         \x20     else if (ce && remaining != 32'd0) remaining <= remaining - 32'd1;\n\
         \x20     if (write && awaddr[11:2] == {control} && wstrb[0]) run <= wdata[0];\n\
         \x20     phase <= phase + 4'd1;\n\
         \x20     // What was written given the design, and what it gives taken.\n\
         \x20     if (write && awaddr[11:2] >= {first} && awaddr[11:2] < {last}) dirty <= 1'b1;\n\
         \x20     else if (phase == 4'd{stage} && dirty) begin\n\
         \x20       dirty <= 1'b0;\n\
         \x20       fresh <= 1'b0;\n\
         \x20     end\n\
         \x20     if (ce) fresh <= 1'b0;\n\
         \x20     else if (phase == 4'd{sample}) fresh <= 1'b1;\n",
        step = word(REG_STEP),
        control = word(REG_CONTROL),
        first = word(INPUTS),
        last = word(INPUTS + 4 * in_words.max(1)),
        stage = STAGE,
        sample = SAMPLE,
    ));
    for port in &inputs {
        v.push_str(&format!(
            "      if (phase == 4'd{STAGE}) staged_{0} <= in_{0};\n",
            port.name
        ));
    }
    for port in &outputs {
        v.push_str(&format!(
            "      if (phase == 4'd{SAMPLE}) held_{0} <= out_{0};\n",
            port.name
        ));
    }
    for port in &inputs {
        for at in 0..port.words() {
            let (low, high) = slice(port, at);
            let mut bytes = Vec::new();
            let mut byte = 0;
            while low + byte * 8 <= high {
                let from = low + byte * 8;
                let to = (from + 7).min(high);
                bytes.push(format!(
                    "        if (wstrb[{byte}]) in_{}[{to}:{from}] <= wdata[{}:{}];",
                    port.name,
                    to - low,
                    from - low
                ));
                byte += 1;
            }
            v.push_str(&format!(
                "      if (write && awaddr[11:2] == {}) begin\n{}\n      end\n",
                word(offsets[&port.name] + 4 * at),
                bytes.join("\n")
            ));
        }
    }
    v.push_str("    end\n\n");
    // Reads.
    v.push_str(&format!(
        "  // A read: its data the cycle after its address.\n\
         \x20 assign arready = !rvalid;\n\
         \x20 assign rresp = 2'b00;\n\
         \x20 always @(posedge clk)\n\
         \x20   if (!rst_n) begin\n\
         \x20     rvalid <= 1'b0;\n\
         \x20     rdata <= 32'd0;\n\
         \x20   end else if (arvalid && !rvalid) begin\n\
         \x20     rvalid <= 1'b1;\n\
         \x20     case (araddr[11:2])\n\
         \x20       {}: rdata <= 32'h{ID:08x};\n\
         \x20       {}: rdata <= {{16'd{in_words}, 16'd{out_words}}};\n\
         \x20       {}: rdata <= {{31'd0, run}};\n\
         \x20       {}: rdata <= remaining;\n\
         \x20       {}: rdata <= cycles[31:0];\n\
         \x20       {}: rdata <= cycles[63:32];\n\
         \x20       {}: rdata <= {{31'd0, remaining != 32'd0 || dirty || !fresh}};\n",
        word(REG_ID),
        word(REG_INFO),
        word(REG_CONTROL),
        word(REG_STEP),
        word(REG_CYCLES_LOW),
        word(REG_CYCLES_HIGH),
        word(REG_STATUS),
    ));
    let readable = |v: &mut String, port: &Port, what: &str| {
        for at in 0..port.words() {
            let (low, high) = slice(port, at);
            let bits = high - low + 1;
            let value = if bits == 32 {
                format!("{what}[{high}:{low}]")
            } else if port.width == 1 {
                format!("{{31'd0, {what}}}")
            } else {
                format!("{{{}'d0, {what}[{high}:{low}]}}", 32 - bits)
            };
            v.push_str(&format!(
                "        {}: rdata <= {value};\n",
                word(offsets[&port.name] + 4 * at)
            ));
        }
    };
    for port in &inputs {
        readable(&mut v, port, &format!("in_{}", port.name));
    }
    for port in &outputs {
        readable(&mut v, port, &format!("held_{}", port.name));
    }
    v.push_str(
        "        default: rdata <= 32'd0;\n\
         \x20     endcase\n\
         \x20   end else if (rvalid && rready) begin\n\
         \x20     rvalid <= 1'b0;\n\
         \x20   end\n\
         endmodule\n",
    );
    Ok(v)
}
