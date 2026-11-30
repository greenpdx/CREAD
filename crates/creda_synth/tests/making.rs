//! What CReda makes of Verilog, looked at: the modules made for each set
//! of parameters, generate blocks' names, nets declared by being used,
//! constants, tristate buffers, and what cannot be made said where.

use creda_core::ir::{BitRef, Design};
use creda_core::value::Bit;
use creda_synth::synthesize;

fn made(text: &str) -> Design {
    synthesize(&[("t.v".into(), text.into())], None)
        .unwrap_or_else(|problems| panic!("{}", problems.join("\n")))
}

fn problems(text: &str) -> Vec<String> {
    match synthesize(&[("t.v".into(), text.into())], None) {
        Ok(_) => panic!("made, though it should not have been"),
        Err(problems) => problems,
    }
}

fn kinds(design: &Design, module: &str) -> Vec<String> {
    let mut kinds: Vec<String> = design
        .module(module)
        .unwrap()
        .instances
        .iter()
        .map(|cell| cell.kind.clone())
        .collect();
    kinds.sort();
    kinds
}

#[test]
fn a_module_made_for_each_set_of_values() {
    let design = made(
        "module inner #(parameter W = 2) (input [W-1:0] a, output [W-1:0] y); assign y = ~a; endmodule\n\
         module top (input [7:0] a, output [7:0] y, output [1:0] z, output [1:0] q);\n\
         inner #(.W(8)) i8 (.a(a), .y(y));\n\
         inner i2 (.a(a[1:0]), .y(z));\n\
         inner #(2) also (.a(a[3:2]), .y(q));\n\
         endmodule\n",
    );
    let mut names: Vec<&str> = design
        .modules
        .iter()
        .map(|module| module.name.as_str())
        .collect();
    names.sort();
    // `#(2)` is what `inner` is given by default: the one module.
    assert_eq!(names, ["inner", "inner#(W=8)", "top"]);
    assert_eq!(design.top().name, "top");
    let eight = design.module("inner#(W=8)").unwrap();
    assert_eq!(
        eight
            .ports
            .iter()
            .map(|port| port.bits.len())
            .collect::<Vec<_>>(),
        [8, 8]
    );
}

#[test]
fn generate_blocks_name_what_is_in_them() {
    let design = made(
        "module top (input [2:0] a, output [2:0] y);\n\
         genvar i;\n\
         for (i = 0; i < 3; i = i + 1) begin : b\n\
           wire n = ~a[i];\n\
           assign y[i] = n;\n\
         end\n\
         if (1) begin\n\
           wire unnamed;\n\
         end\n\
         endmodule\n",
    );
    let nets: Vec<&str> = design
        .top()
        .nets
        .iter()
        .filter(|net| net.public)
        .map(|net| net.name.as_str())
        .collect();
    assert_eq!(
        nets,
        ["a", "y", "b[0].n", "b[1].n", "b[2].n", "genblk1.unnamed"]
    );
}

#[test]
fn a_net_used_and_not_declared_is_a_wire_of_one_bit() {
    let design =
        made("module top (input a, input b, output y); and (t, a, b); not (y, t); endmodule");
    let t = design
        .top()
        .nets
        .iter()
        .find(|net| net.name == "t")
        .unwrap();
    assert_eq!(t.bits.len(), 1);
}

#[test]
fn constants_folded_and_x_given_to_a_cell_a_zero() {
    let design = made(
        "module top (input [3:0] a, output [3:0] y, output [7:0] k);\n\
         localparam P = 3 * 4 + 1;\n\
         assign k = P << 2;\n\
         assign y = a & 4'b1x0x;\n\
         endmodule\n",
    );
    // `k` is driven by the constant itself: no arithmetic was made.
    assert_eq!(kinds(&design, "top"), ["$and", "$pos", "$pos"]);
    let and = design
        .top()
        .instances
        .iter()
        .find(|cell| cell.kind == "$and")
        .unwrap();
    let b = &and.conns.iter().find(|conn| conn.port == "B").unwrap().bits;
    assert_eq!(
        b,
        &[
            BitRef::Const(Bit::Zero),
            BitRef::Const(Bit::Zero),
            BitRef::Const(Bit::Zero),
            BitRef::Const(Bit::One)
        ]
    );
    let pos = design
        .top()
        .instances
        .iter()
        .find(|cell| {
            cell.conns
                .iter()
                .any(|conn| conn.port == "Y" && conn.bits.len() == 8)
        })
        .unwrap();
    let value: Vec<BitRef> = pos
        .conns
        .iter()
        .find(|conn| conn.port == "A")
        .unwrap()
        .bits
        .clone();
    assert_eq!(
        value[..6],
        [0, 0, 1, 0, 1, 1].map(|bit| BitRef::Const(if bit == 1 { Bit::One } else { Bit::Zero }))
    );
}

#[test]
fn a_choice_of_z_is_a_tristate_buffer() {
    let design = made(
        "module top (input [3:0] a, input [3:0] b, input e, input f, output [3:0] bus, output [3:0] other);\n\
         assign bus = e ? a : 4'bz;\n\
         assign bus = f ? 4'bz : b;\n\
         bufif1 (other[0], a[0], e);\n\
         endmodule\n",
    );
    assert_eq!(
        kinds(&design, "top"),
        ["$not", "$tribuf", "$tribuf", "$tribuf"]
    );
}

#[test]
fn a_constant_function_run() {
    let design = made(
        "module top (output [7:0] y);\n\
         function integer fact(input integer n);\n\
           integer i;\n\
           begin fact = 1; for (i = 2; i <= n; i = i + 1) fact = fact * i; end\n\
         endfunction\n\
         localparam F = fact(5);\n\
         assign y = F;\n\
         endmodule\n",
    );
    let pos = &design.top().instances[0];
    let bits = &pos.conns.iter().find(|conn| conn.port == "A").unwrap().bits;
    let value: u64 = bits
        .iter()
        .enumerate()
        .map(|(at, bit)| u64::from(*bit == BitRef::Const(Bit::One)) << at)
        .sum();
    assert_eq!(value, 120);
}

#[test]
fn what_cannot_be_made_said_where_it_is() {
    assert_eq!(
        problems("module top (input a); nope u (.a(a)); endmodule"),
        ["t.v:1:23: there is no module `nope`"]
    );
    assert_eq!(
        problems(
            "module c (input a); endmodule\nmodule top (input a); c u (.a(a), .b(a)); endmodule"
        ),
        ["t.v:2:25: `c` has no port `b`"]
    );
    assert_eq!(
        problems("module top (input [3:0] a, output y); wire [a:0] w; endmodule"),
        ["t.v:1:45: expected a constant"]
    );
    assert_eq!(
        problems("module top (input c, input [1:0] a); reg [3:0] m [0:3][0:1]; endmodule"),
        ["t.v:1:38: a memory of more than one dimension is not taken"]
    );
    assert_eq!(
        problems(
            "module top (input c, input d); always @(posedge c) $display(\"%d\", d); endmodule"
        ),
        [
            "t.v:1:52: `$display` in a design prints when it runs: Yosys makes it a `$print` cell, which the simulator has no model of"
        ]
    );
    assert_eq!(
        problems("module top (output reg c); always #5 c = ~c; endmodule"),
        ["t.v:1:28: `always` that waits a time is for a testbench, not a design"]
    );
    assert_eq!(
        problems(
            "module top (input c, input r, input s, output reg q); always @(posedge c or posedge r or posedge s) if (r) q <= 0; else if (s) q <= 1; else q <= ~q; endmodule"
        ),
        ["t.v:1:55: more than one control that does not wait for the clock is not taken"]
    );
    assert_eq!(
        problems(
            "module top (input c, input r, output reg q); always @(posedge c or posedge r) q <= ~q; endmodule"
        ),
        ["t.v:1:46: a block on more than one edge begins with an `if` on all but the clock"]
    );
    assert_eq!(
        problems(
            "module top (input [3:0] a, output reg y); integer i; always @* for (i = 0; i < a; i = i + 1) y = ~y; endmodule"
        ),
        ["t.v:1:76: a loop whose end is not known when the design is made"]
    );
    assert_eq!(
        problems("module top (output y); top u (.y(y)); endmodule"),
        ["every module is placed by another: which is the top?"]
    );
    assert_eq!(
        problems("module top (input a); assign y = nope; endmodule"),
        ["t.v:1:34: there is no `nope`"]
    );
    assert_eq!(
        problems("module top; assign = ; endmodule"),
        ["t.v:1:20: expected a value, not `=`"]
    );
}

/// The cells a block makes, as Yosys's `proc` and `opt_dff` make them.
fn cells_of(body: &str) -> Vec<String> {
    let design = made(&format!(
        "module top (input clk, input rst, input arst_n, input en, input x, input [1:0] s, input [2:0] p, input [3:0] a, input [3:0] b, output reg [3:0] q);\n{body}\nendmodule\n"
    ));
    let mut kinds: Vec<String> = design
        .top()
        .instances
        .iter()
        .map(|cell| cell.kind.clone())
        .filter(|kind| kind != "$pos")
        .collect();
    kinds.sort();
    kinds
}

#[test]
fn a_block_on_an_edge_makes_the_flop_yosys_does() {
    assert_eq!(cells_of("always @(posedge clk) q <= a;"), ["$dff"]);
    assert_eq!(cells_of("always @(negedge clk) q <= a;"), ["$dff"]);
    assert_eq!(cells_of("always @(posedge clk) if (en) q <= a;"), ["$dffe"]);
    assert_eq!(
        cells_of("always @(posedge clk) if (rst) q <= 0; else q <= a;"),
        ["$sdff"]
    );
    assert_eq!(
        cells_of("always @(posedge clk) if (rst) q <= 0; else if (en) q <= a;"),
        ["$sdffe"]
    );
    assert_eq!(
        cells_of("always @(posedge clk) if (en) begin if (rst) q <= 0; else q <= a; end"),
        ["$sdffce"]
    );
    assert_eq!(
        cells_of("always @(posedge clk or negedge arst_n) if (!arst_n) q <= 5; else q <= a;"),
        ["$adff"]
    );
    assert_eq!(
        cells_of(
            "always @(posedge clk or negedge arst_n) if (!arst_n) q <= 5; else if (en) q <= a;"
        ),
        ["$adffe"]
    );
    assert_eq!(
        cells_of("always @(posedge clk or negedge arst_n) if (!arst_n) q <= b; else q <= a;"),
        ["$aldff"]
    );
    // Two conditions that keep it: an enable of both.
    assert_eq!(
        cells_of("always @(posedge clk) if (en) if (x) q <= a;"),
        ["$dffe", "$reduce_and"]
    );
    // As Yosys has it: the kept path X (so 0), the choices left.
    assert_eq!(
        cells_of("always @(posedge clk) if (en) q <= a; else if (x) q <= b;"),
        ["$dffe", "$mux", "$mux", "$reduce_bool"]
    );
    // A constant every time: no flop.
    assert_eq!(
        cells_of(
            "integer i; always @(posedge clk) begin for (i = 0; i < 4; i = i + 1) q[i] <= 1'b1; end"
        ),
        Vec::<String>::new()
    );
}

#[test]
fn the_flop_s_controls_are_where_yosys_puts_them() {
    let design = made(
        "module top (input clk, input arst_n, input en, input [3:0] a, output reg [3:0] q);\n\
         always @(posedge clk or negedge arst_n) if (!arst_n) q <= 4'd5; else if (en) q <= a;\n\
         endmodule\n",
    );
    let flop = design
        .top()
        .instances
        .iter()
        .find(|cell| cell.kind == "$adffe")
        .unwrap();
    let param = |name: &str| match &flop.params[name] {
        creda_core::ir::Param::Bits(value) => value.to_u64().unwrap(),
        _ => panic!(),
    };
    assert_eq!(
        (
            param("ARST_POLARITY"),
            param("ARST_VALUE"),
            param("EN_POLARITY"),
            param("CLK_POLARITY")
        ),
        (0, 5, 1, 1)
    );
    let port = |name: &str| {
        flop.conns
            .iter()
            .find(|conn| conn.port == name)
            .unwrap()
            .bits
            .clone()
    };
    let named = |name: &str| {
        design
            .top()
            .ports
            .iter()
            .find(|each| each.name == name)
            .unwrap()
            .bits
            .clone()
    };
    assert_eq!(port("ARST"), named("arst_n"));
    assert_eq!(port("EN"), named("en"));
    assert_eq!(port("D"), named("a"));
    assert_eq!(port("Q"), named("q"));
}

#[test]
fn a_block_on_levels_drives_or_latches_as_yosys_does() {
    assert_eq!(cells_of("always @* if (en) q = a; else q = b;"), ["$mux"]);
    // Every value of `s` has an item: no latch.
    assert_eq!(
        cells_of("always @* case (s) 0: q = a; 1: q = b; 2: q = ~a; 3: q = ~b; endcase"),
        ["$eq", "$eq", "$eq", "$logic_not", "$not", "$not", "$pmux"]
    );
    assert_eq!(cells_of("always @* if (en) q = a;"), ["$dlatch"]);
    assert_eq!(
        cells_of("always @* case (s) 0: q = a; 1: q = b; endcase"),
        [
            "$and",
            "$dlatch",
            "$eq",
            "$logic_not",
            "$mux",
            "$not",
            "$not"
        ]
    );
    // Items that overlap: first first, a chain; that do not, a `$pmux`.
    assert_eq!(
        cells_of("always @* casez (p) 3'b1??: q = a; 3'b?1?: q = b; default: q = 0; endcase"),
        ["$mux", "$mux"]
    );
    assert_eq!(
        cells_of("always @* casez (p) 3'b1??: q = a; 3'b01?: q = b; default: q = 0; endcase"),
        ["$eq", "$pmux"]
    );
    // An item no value reaches is left out.
    assert_eq!(
        cells_of(
            "always @* casez (p) 3'b1??: q = a; 3'b01?: q = b; 3'b?11: q = ~a; default: q = 0; endcase"
        ),
        ["$eq", "$pmux"]
    );
    assert_eq!(
        cells_of("always @* if (en) q = a; else q = 4'bz;"),
        ["$tribuf"]
    );
}

#[test]
fn a_latch_is_open_while_its_enable_is() {
    let design = made(
        "module top (input en, input [3:0] d, output reg [3:0] q); always @* if (!en) q = d; endmodule",
    );
    let latch = design
        .top()
        .instances
        .iter()
        .find(|cell| cell.kind == "$dlatch")
        .unwrap();
    let polarity = match &latch.params["EN_POLARITY"] {
        creda_core::ir::Param::Bits(value) => value.to_u64().unwrap(),
        _ => panic!(),
    };
    assert_eq!(polarity, 0);
    let en = &latch
        .conns
        .iter()
        .find(|conn| conn.port == "EN")
        .unwrap()
        .bits;
    assert_eq!(en, &design.top().ports[0].bits);
}

#[test]
fn power_up_values_are_kept_on_the_nets() {
    let design = made(
        "module top (input clk, output reg [3:0] a = 4'd9, output reg [3:0] b);\n\
         reg [3:0] c = 4'b1010;\n\
         initial c[0] = 1'b1;\n\
         initial b[1:0] = 2'b01;\n\
         always @(posedge clk) begin a <= a + 1; b <= b + 1; c <= ~c; end\n\
         endmodule\n",
    );
    let init = |name: &str| {
        format!(
            "{:?}",
            design
                .top()
                .nets
                .iter()
                .find(|net| net.name == name)
                .unwrap()
                .init
                .clone()
                .unwrap()
        )
    };
    let a = creda_core::value::Value::from_u64(4, 9);
    assert_eq!(init("a"), format!("{a:?}"));
    assert!(
        init("b").contains("xx01") || init("b").contains("XX01"),
        "{}",
        init("b")
    );
    // An `initial` of one bit keeps the declaration's others.
    let c = creda_core::value::Value::from_u64(4, 11);
    assert_eq!(init("c"), format!("{c:?}"));
}

#[test]
fn a_function_and_a_task_run_on_values() {
    let kinds = cells_of(
        "function [3:0] twice(input [3:0] v); twice = v + v; endfunction\n\
         task automatic flip(input [3:0] v, output [3:0] w); w = ~v; endtask\n\
         always @* begin q = twice(a); flip(q, q); end",
    );
    assert_eq!(kinds, ["$add", "$not"]);
}

#[test]
fn a_tristate_drives_what_is_chosen_with_the_enable_on() {
    for (body, value) in [
        ("if (en) q = a; else q = 4'bz;", "a"),
        ("if (en) q = 4'bz; else q = b;", "b"),
    ] {
        let design = made(&format!(
            "module top (input en, input [3:0] a, input [3:0] b, output reg [3:0] q);\nalways @* {body}\nendmodule\n"
        ));
        let buffer = design
            .top()
            .instances
            .iter()
            .find(|cell| cell.kind == "$tribuf")
            .unwrap();
        let driven = &buffer
            .conns
            .iter()
            .find(|conn| conn.port == "A")
            .unwrap()
            .bits;
        let port = &design
            .top()
            .ports
            .iter()
            .find(|port| port.name == value)
            .unwrap()
            .bits;
        assert_eq!(driven, port, "{body}");
    }
}

#[test]
fn a_reset_whose_constant_is_the_else_s_is_on_low() {
    let design = made(
        "module top (input clk, input go, input [3:0] a, output reg [3:0] q);\n\
         always @(posedge clk) if (go) q <= a; else q <= 4'd0;\n\
         endmodule\n",
    );
    let flop = design
        .top()
        .instances
        .iter()
        .find(|cell| cell.kind == "$sdff")
        .unwrap();
    match &flop.params["SRST_POLARITY"] {
        creda_core::ir::Param::Bits(value) => assert_eq!(value.to_u64(), Some(0)),
        _ => panic!(),
    }
}

#[test]
fn flops_alike_but_for_their_power_up_are_two() {
    let design = made(
        "module top (input clk, input [3:0] a, output reg [3:0] p = 4'd1, output reg [3:0] q = 4'd2, output reg [3:0] r, output reg [3:0] s);\n\
         always @(posedge clk) begin p <= a; q <= a; r <= a; s <= a; end\n\
         endmodule\n",
    );
    // `r` and `s` start alike, and are one.
    let flops = design
        .top()
        .instances
        .iter()
        .filter(|cell| cell.kind == "$dff")
        .count();
    assert_eq!(flops, 3);
}

fn memory_of(design: &Design) -> &creda_core::ir::Instance {
    design
        .top()
        .instances
        .iter()
        .find(|cell| cell.kind == "$mem_v2")
        .expect("a memory")
}

fn param(cell: &creda_core::ir::Instance, name: &str) -> creda_core::value::Value {
    match &cell.params[name] {
        creda_core::ir::Param::Bits(value) => value.clone(),
        creda_core::ir::Param::Str(text) => panic!("{name} is {text:?}"),
    }
}

#[test]
fn a_memory_is_one_cell_with_its_ports_as_yosys_collects_them() {
    let design = made(
        "module top (input clk, input we, input [1:0] b, input [3:0] wa, input [3:0] ra, input [7:0] d, output [7:0] q, output [7:0] r, output reg [7:0] s);\n\
         reg [7:0] m [0:15];\n\
         always @(posedge clk) begin\n\
           if (we) m[wa] <= d;\n\
           if (b[0]) m[ra][3:0] <= d[3:0];\n\
           s <= m[ra];\n\
         end\n\
         assign q = m[ra];\n\
         assign r = m[wa];\n\
         endmodule\n",
    );
    let memory = memory_of(&design);
    let number = |name: &str| param(memory, name).to_u64().unwrap();
    // `m[ra]` read twice is one port.
    assert_eq!(
        (
            number("SIZE"),
            number("WIDTH"),
            number("ABITS"),
            number("OFFSET")
        ),
        (16, 8, 4, 0)
    );
    assert_eq!((number("RD_PORTS"), number("WR_PORTS")), (2, 2));
    assert_eq!(number("RD_CLK_ENABLE"), 0);
    assert_eq!((number("WR_CLK_ENABLE"), number("WR_CLK_POLARITY")), (3, 3));
    // The later write wins: port 1 over port 0.
    assert_eq!(number("WR_PRIORITY_MASK"), 0b0100);
    match &memory.params["MEMID"] {
        creda_core::ir::Param::Str(text) => assert_eq!(text, "\\m"),
        _ => panic!(),
    }
    // The second write's enable: the low four bits only.
    let enable = &memory
        .conns
        .iter()
        .find(|conn| conn.port == "WR_EN")
        .unwrap()
        .bits;
    let b0 = design
        .top()
        .ports
        .iter()
        .find(|port| port.name == "b")
        .unwrap()
        .bits[0];
    assert!(enable[8..12].iter().all(|bit| *bit == b0), "{enable:?}");
    assert!(
        enable[12..16]
            .iter()
            .all(|bit| *bit == BitRef::Const(Bit::Zero)),
        "{enable:?}"
    );
}

#[test]
fn a_memory_s_contents_from_an_initial_and_from_a_file() {
    let design = made(
        "module top (input [1:0] a, output [3:0] q);\n\
         reg [3:0] m [1:4];\n\
         integer i;\n\
         initial begin for (i = 1; i <= 3; i = i + 1) m[i] = i * 3; m[2][3] = 1'b1; end\n\
         assign q = m[a];\n\
         endmodule\n",
    );
    let memory = memory_of(&design);
    assert_eq!(param(memory, "OFFSET").to_u64(), Some(1));
    // Words 1, 2, 3 given (2 with its top bit set too), 4 not: X.
    assert_eq!(format!("{}", param(memory, "INIT")), "xxxx100111100011");
    let read = |name: &str| match name {
        "words.hex" => Some("// a comment\n5 a\n@3 f /* more */ x\n@1a 7\n".to_owned()),
        _ => None,
    };
    let design = creda_synth::synthesize_reading(
        &[("t.v".into(), "module top (input [2:0] a, output [3:0] q);\nreg [3:0] m [0:4];\ninitial $readmemh(\"words.hex\", m);\nassign q = m[a];\nendmodule\n".into())],
        None,
        &read,
    )
    .unwrap();
    assert_eq!(
        format!("{}", param(memory_of(&design), "INIT")),
        "xxxx1111xxxx10100101"
    );
    let problems = creda_synth::synthesize_reading(
        &[("t.v".into(), "module top (input [2:0] a, output [3:0] q);\nreg [3:0] m [0:4];\ninitial $readmemh(\"gone.hex\", m);\nassign q = m[a];\nendmodule\n".into())],
        None,
        &read,
    )
    .unwrap_err();
    assert_eq!(
        problems,
        ["t.v:3:19: `gone.hex` cannot be read: give it with the sources"]
    );
}

#[test]
fn a_memory_written_where_a_cell_cannot_be_is_registers() {
    // Cleared by a reset that does not wait, as a register file is: a
    // register a word, each with that reset, named for its word.
    let design = made(
        "module top (input c, input r, input [1:0] a, input [3:0] d, input [1:0] b, output [3:0] q);\n\
         reg [3:0] m [0:3];\n\
         integer i;\n\
         always @(posedge c or posedge r) if (r) for (i = 0; i < 4; i = i + 1) m[i] <= 0; else m[a] <= d;\n\
         assign q = m[b];\n\
         endmodule\n",
    );
    let kinds: Vec<&str> = design
        .top()
        .instances
        .iter()
        .map(|cell| cell.kind.as_str())
        .collect();
    assert!(!kinds.contains(&"$mem_v2"), "{kinds:?}");
    assert_eq!(
        kinds.iter().filter(|kind| **kind == "$adffe").count(),
        4,
        "{kinds:?}"
    );
    let names: Vec<&str> = design
        .top()
        .nets
        .iter()
        .filter(|net| net.public)
        .map(|net| net.name.as_str())
        .collect();
    for word in ["m[0]", "m[1]", "m[2]", "m[3]"] {
        assert!(names.contains(&word), "{names:?}");
    }
    // Written in a block on levels: logic, no memory, no latch.
    let design = made(
        "module top (input [1:0] a, input [3:0] d, output reg [3:0] q);\n\
         reg [3:0] m [0:1];\n\
         always @* begin m[0] = d; m[1] = ~d; q = m[a[0]]; end\n\
         endmodule\n",
    );
    let kinds: Vec<&str> = design
        .top()
        .instances
        .iter()
        .map(|cell| cell.kind.as_str())
        .collect();
    assert!(
        !kinds
            .iter()
            .any(|kind| *kind == "$mem_v2" || *kind == "$dlatch"),
        "{kinds:?}"
    );
    // Still a memory cell: one written on a clock alone.
    let design = made(
        "module top (input c, input [1:0] a, input [3:0] d, output [3:0] q); reg [3:0] m [0:3]; always @(posedge c) m[a] <= d; assign q = m[a]; endmodule",
    );
    assert!(
        design
            .top()
            .instances
            .iter()
            .any(|cell| cell.kind == "$mem_v2")
    );
    assert_eq!(
        problems("module top (output [3:0] q); reg [3:0] m [0:3]; assign q = m; endmodule"),
        ["t.v:1:60: `m` is a memory: it is read a word at a time"]
    );
}

#[test]
fn the_top_given_values_keeps_its_name() {
    let text = "module top #(parameter W = 2) (input [W-1:0] a, output [W-1:0] y); assign y = ~a; endmodule";
    let design = creda_synth::synthesize_with(
        &[("t.v".into(), text.into())],
        None,
        &[("W".into(), "8".into())],
        &|_| None,
    )
    .unwrap();
    assert_eq!(design.top().name, "top");
    assert_eq!(design.top().ports[0].bits.len(), 8);
    let design = creda_synth::synthesize_with(
        &[("t.v".into(), text.into())],
        None,
        &[("W".into(), "3'd5".into())],
        &|_| None,
    )
    .unwrap();
    assert_eq!(design.top().ports[0].bits.len(), 5);
    let problems = creda_synth::synthesize_with(
        &[("t.v".into(), text.into())],
        None,
        &[("W".into(), "eight".into())],
        &|_| None,
    )
    .unwrap_err();
    assert_eq!(problems, ["`W=eight`: `eight` is not a Verilog number"]);
    let problems = creda_synth::synthesize_with(
        &[("t.v".into(), text.into())],
        None,
        &[("V".into(), "1".into())],
        &|_| None,
    )
    .unwrap_err();
    assert_eq!(problems, ["`top` has no parameter `V`"]);
}

#[test]
fn a_memory_s_addresses_are_as_wide_as_its_last_index() {
    for (range, abits) in [
        ("[0:15]", 4),
        ("[0:16]", 5),
        ("[0:1]", 1),
        ("[0:2]", 2),
        ("[8:11]", 4),
    ] {
        let design = made(&format!(
            "module top (input [4:0] a, output [3:0] q); reg [3:0] m {range}; assign q = m[a]; endmodule"
        ));
        assert_eq!(
            param(memory_of(&design), "ABITS").to_u64(),
            Some(abits),
            "{range}"
        );
    }
    // `@1a` is hex: past the end of five words, nothing.
    let read = |_: &str| Some("@1a 7\n@2 3\n".to_owned());
    let design = creda_synth::synthesize_reading(
        &[("t.v".into(), "module top (input [4:0] a, output [3:0] q);\nreg [3:0] m [0:31];\ninitial $readmemh(\"w.hex\", m);\nassign q = m[a];\nendmodule\n".into())],
        None,
        &read,
    )
    .unwrap();
    let init = format!("{}", param(memory_of(&design), "INIT"));
    let word = |at: usize| init[init.len() - 4 * (at + 1)..init.len() - 4 * at].to_owned();
    assert_eq!(
        (word(26), word(2), word(10)),
        ("0111".to_owned(), "0011".to_owned(), "xxxx".to_owned())
    );
}

#[test]
fn a_case_said_to_be_parallel_or_full_is_taken_so() {
    // Items that overlap, said parallel: a `$pmux`, as Yosys makes it.
    assert!(cells_of("always @* (* parallel_case *) casez (p) 3'b1??: q = a; 3'b?1?: q = b; default: q = 0; endcase").contains(&"$pmux".to_owned()));
    assert!(
        !cells_of("always @* casez (p) 3'b1??: q = a; 3'b?1?: q = b; default: q = 0; endcase")
            .contains(&"$pmux".to_owned())
    );
    // Not every value has an item, but it is said full: no latch.
    assert!(
        !cells_of("always @* (* full_case *) case (s) 0: q = a; 1: q = b; endcase")
            .contains(&"$dlatch".to_owned())
    );
    assert!(
        cells_of("always @* case (s) 0: q = a; 1: q = b; endcase").contains(&"$dlatch".to_owned())
    );
}

#[test]
fn a_flop_that_is_a_constant_makes_those_it_feeds_constants() {
    // `b` takes `a`, which only ever takes 0: both 0, no flop.
    let kinds = cells_of(
        "reg b0; always @(posedge clk) if (en) begin q[0] <= 1'b0; b0 <= q[0]; q[1] <= b0; end",
    );
    assert!(!kinds.iter().any(|kind| kind.contains("dff")), "{kinds:?}");
}
