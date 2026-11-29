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
        problems("module top (input c, output reg q); always @(posedge c) q <= ~q; endmodule"),
        ["t.v:1:37: `always` is not read yet: blocks of statements come in V6"]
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
