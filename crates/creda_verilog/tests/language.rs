//! The language, piece by piece: what is read and how it is written,
//! the preprocessor, and errors said where they are.

use creda_verilog::ast::{ExprKind, ItemKind, Ports, StmtKind};
use creda_verilog::{read, read_text, tokens, write};

/// Reads with no problems, writes, and checks the writing reads to the
/// same tokens and writes the same again. Gives what was written.
fn round(text: &str) -> String {
    let first = read_text("t.v", text);
    assert!(first.problems.is_empty(), "{}", first.said().join("\n"));
    let written = write(&first);
    let second = read_text("t.v", &written);
    assert!(
        second.problems.is_empty(),
        "written:\n{written}\n{}",
        second.said().join("\n")
    );
    assert_eq!(
        tokens("t.v", text, &|_| None, &[]),
        tokens("t.v", &written, &|_| None, &[]),
        "written:\n{written}"
    );
    assert_eq!(write(&second), written);
    written
}

#[test]
fn a_messy_module_written_in_one_layout() {
    let text = "module   counter #(parameter WIDTH=8)(input clk,input rst,\n\
                output reg [WIDTH-1:0] q);\n\
                // count up\n\
                always @(posedge clk)  if(rst) q<=0; else q<=q+1'b1; // wraps\n\
                \n\n\n\
                endmodule\n";
    assert_eq!(
        round(text),
        "module counter #(parameter WIDTH = 8) (input clk, input rst, output reg [WIDTH-1:0] q);\n\
         \x20 // count up\n\
         \x20 always @(posedge clk)\n\
         \x20   if (rst)\n\
         \x20     q <= 0;\n\
         \x20   else\n\
         \x20     q <= q + 1'b1; // wraps\n\
         endmodule\n"
    );
}

#[test]
fn blocks_and_branches_laid_out() {
    let text = "module m; always @* begin : comb if (a) begin x = 1; end else if (b) x = 2; else begin x = 3; end\n\
                case (s) 2'b00: y = 0; 2'b01, 2'b10: begin y = 1; end default y = 2; endcase end endmodule";
    assert_eq!(
        round(text),
        "module m;\n\
         \x20 always @* begin : comb\n\
         \x20   if (a) begin\n\
         \x20     x = 1;\n\
         \x20   end else if (b)\n\
         \x20     x = 2;\n\
         \x20   else begin\n\
         \x20     x = 3;\n\
         \x20   end\n\
         \x20   case (s)\n\
         \x20     2'b00: y = 0;\n\
         \x20     2'b01, 2'b10: begin\n\
         \x20       y = 1;\n\
         \x20     end\n\
         \x20     default y = 2;\n\
         \x20   endcase\n\
         \x20 end\n\
         endmodule\n"
    );
}

#[test]
fn a_long_port_list_and_instance_one_to_a_line() {
    let text = "module top(input clk, input rst, input [31:0] instruction, output [31:0] immediate, output valid);\n\
                decoder #(.XLEN(32)) u_decoder (.clk(clk), .rst(rst), .instruction(instruction), .immediate(immediate), .valid(valid));\n\
                endmodule";
    assert_eq!(
        round(text),
        "module top (\n\
         \x20 input clk,\n\
         \x20 input rst,\n\
         \x20 input [31:0] instruction,\n\
         \x20 output [31:0] immediate,\n\
         \x20 output valid\n\
         );\n\
         \x20 decoder #(.XLEN(32)) u_decoder (\n\
         \x20   .clk(clk),\n\
         \x20   .rst(rst),\n\
         \x20   .instruction(instruction),\n\
         \x20   .immediate(immediate),\n\
         \x20   .valid(valid)\n\
         \x20 );\n\
         endmodule\n"
    );
}

#[test]
fn the_user_testbench_read_as_it_is() {
    let text = "module testbench(); \n\nreg [31:0] i_instruction = 0;\nwire [31:0] o_immediate;\n\n\n\n top ai45( .i_instruction(i_instruction), .o_immediate(o_immediate)); \n\n\ninitial begin \n\n    #1000 $finish; \n\nend \n\n\n\ninitial begin \n\n    $dumpfile(\"testbench.vcd\");\n\n    $dumpvars(0,testbench);\n\nend \n\n\n\nendmodule \n";
    let written = round(text);
    assert_eq!(
        written,
        "module testbench ();\n\
         \n\
         \x20 reg [31:0] i_instruction = 0;\n\
         \x20 wire [31:0] o_immediate;\n\
         \n\
         \x20 top ai45 (.i_instruction(i_instruction), .o_immediate(o_immediate));\n\
         \n\
         \x20 initial begin\n\
         \x20   #1000 $finish;\n\
         \x20 end\n\
         \n\
         \x20 initial begin\n\
         \x20   $dumpfile(\"testbench.vcd\");\n\
         \n\
         \x20   $dumpvars(0, testbench);\n\
         \x20 end\n\
         endmodule\n"
    );
    let read = read_text("tb.v", text);
    let ItemKind::Module(module) = &read.source.items[0].kind else {
        panic!()
    };
    assert_eq!(module.name, "testbench");
    assert_eq!(module.ports, Ports::Old(Vec::new()));
    let ItemKind::Instance(instance) = &module.items[2].kind else {
        panic!("{:?}", module.items[2].kind)
    };
    assert_eq!(
        (instance.module.as_str(), instance.items[0].name.as_str()),
        ("top", "ai45")
    );
}

#[test]
fn systemverilog_taken() {
    round(
        "typedef enum logic [1:0] {IDLE, RUN = 2'd1, DONE} state_t;\n\
         module m (input logic clk, input logic [7:0] d, output logic [7:0] q);\n\
         \x20 state_t state;\n\
         \x20 int count = 0;\n\
         \x20 always_ff @(posedge clk) begin : regs\n\
         \x20   q <= d;\n\
         \x20   count++;\n\
         \x20   count += 2;\n\
         \x20 end : regs\n\
         \x20 always_comb begin\n\
         \x20   unique case (state)\n\
         \x20     IDLE: q2 = '0;\n\
         \x20     default: q2 = '1;\n\
         \x20   endcase\n\
         \x20   for (int i = 0; i < 4; i++) x[i] = signed'(y) >>> 1;\n\
         \x20   if (bad) $error(\"bad %d\", count);\n\
         \x20 end\n\
         endmodule : m\n",
    );
}

#[test]
fn verilog_2005_taken() {
    let written = round(
        "`timescale 1ns / 1ps\n\
         `default_nettype none\n\
         module g #(parameter N = 4, localparam M = N * 2) (a, b, .c(cc), y);\n\
         \x20 input [N-1:0] a, b;\n\
         \x20 input cc;\n\
         \x20 output y;\n\
         \x20 wire #(1, 2) w = a & b;\n\
         \x20 tri1 [3:0] t;\n\
         \x20 reg signed [7:0] r [0:15];\n\
         \x20 integer k;\n\
         \x20 real f = 1.5e-3;\n\
         \x20 event go;\n\
         \x20 genvar i;\n\
         \x20 and #2 g1 (y, a[0], b[0]), g2 (z, a[1], b[1]);\n\
         \x20 bufif1 (strong0, weak1) (o, a[2], cc);\n\
         \x20 assign (strong0, strong1) z2 = {2{a}} | {b, 2'b0} ^ ~&a;\n\
         \x20 generate\n\
         \x20   for (i = 0; i < N; i = i + 1) begin : bits\n\
         \x20     assign q[i] = a[i] ? b[i +: 1] : b[N-1 -: 1];\n\
         \x20   end\n\
         \x20   if (N > 2) begin : big\n\
         \x20     sub #(N) s (.x(a), .y());\n\
         \x20   end else\n\
         \x20     sub s2 (a, , y);\n\
         \x20 endgenerate\n\
         \x20 function automatic [7:0] twice(input [7:0] v);\n\
         \x20   twice = v << 1;\n\
         \x20 endfunction\n\
         \x20 task show;\n\
         \x20   input [7:0] v;\n\
         \x20   begin\n\
         \x20     $display(\"%h\", v);\n\
         \x20   end\n\
         \x20 endtask\n\
         \x20 initial begin\n\
         \x20   k = 0;\n\
         \x20   repeat (3) @(posedge cc or negedge a[0]) k = k + 1;\n\
         \x20   wait (k == 3) -> go;\n\
         \x20   @go;\n\
         \x20   forever #5 r[0] = #1 -r[0];\n\
         \x20   fork\n\
         \x20     #1 show(8'h0f);\n\
         \x20   join\n\
         \x20   force y = 1'b0;\n\
         \x20   release y;\n\
         \x20   disable bits;\n\
         \x20   while (k < 10) k = k + 1;\n\
         \x20   casez (a)\n\
         \x20     4'b1???: k = 1;\n\
         \x20   endcase\n\
         \x20 end\n\
         \x20 specify\n\
         \x20   (a => y) = 1;\n\
         \x20 endspecify\n\
         endmodule\n",
    );
    assert!(written.contains("`timescale 1ns / 1ps\n"));
    assert!(written.contains("  and #2 g1 (y, a[0], b[0]), g2 (z, a[1], b[1]);\n"));
    assert!(written.contains("    for (i = 0; i < N; i = i + 1) begin : bits\n"));
}

#[test]
fn expressions_keep_their_parentheses_and_spelling() {
    let read = read_text(
        "t.v",
        "module m; assign y = (a + b) * c - - d + 8'hFf + 'b1 + 'sd3 + 3 'h 7; endmodule",
    );
    assert!(read.problems.is_empty(), "{:?}", read.said());
    let written = write(&read);
    assert!(
        written.contains("assign y = (a + b) * c - -d + 8'hFf + 'b1 + 'sd3 + 3'h7;"),
        "{written}"
    );
    // Built, not read: parentheses where the operators need them.
    let ItemKind::Module(module) = &read.source.items[0].kind else {
        panic!()
    };
    let ItemKind::Assign { assigns, .. } = &module.items[0].kind else {
        panic!()
    };
    let ExprKind::Binary(left, op, _) = &assigns[0].1.kind else {
        panic!()
    };
    assert_eq!(op, "+");
    let made = creda_verilog::ast::Expr::new(
        ExprKind::Binary(
            Box::new(creda_verilog::ast::Expr::new(
                ExprKind::Name("a".into()),
                Default::default(),
            )),
            "*".into(),
            Box::new(creda_verilog::ast::Expr::new(
                ExprKind::Binary(
                    Box::new(creda_verilog::ast::Expr::new(
                        ExprKind::Name("b".into()),
                        Default::default(),
                    )),
                    "+".into(),
                    Box::new(creda_verilog::ast::Expr::new(
                        ExprKind::Name("c".into()),
                        Default::default(),
                    )),
                ),
                Default::default(),
            )),
        ),
        Default::default(),
    );
    assert_eq!(creda_verilog::write::expr(&made), "a * (b + c)");
    let _ = left;
}

#[test]
fn macros_and_conditions_and_includes() {
    let include = |name: &str| {
        (name == "defs.vh")
            .then(|| "`define W 8\n`define MAX(a, b) ((a) > (b) ? (a) : (b))\n".to_owned())
    };
    let text = "`include \"defs.vh\"\n\
                `ifdef FAST\n\
                module fast; endmodule\n\
                `elsif SLOW\n\
                module slow; endmodule\n\
                `else\n\
                module m; wire [`W-1:0] x = `MAX(1, 2); wire [31:0] l = `__LINE__; endmodule\n\
                `endif\n";
    let read = read("t.v", text, &include, &[]);
    assert!(read.problems.is_empty(), "{:?}", read.said());
    let modules: Vec<&str> = read
        .source
        .items
        .iter()
        .filter_map(|item| match &item.kind {
            ItemKind::Module(module) => Some(module.name.as_str()),
            _ => None,
        })
        .collect();
    assert_eq!(modules, ["m"]);
    let written = write(&read);
    assert!(
        written.contains("wire [8-1:0] x = ((1) > (2) ? (1) : (2));"),
        "{written}"
    );
    assert!(written.contains("wire [31:0] l = 7;"), "{written}");
    // What came from the included file is its `include.
    assert!(written.starts_with("`include \"defs.vh\"\n"), "{written}");
    assert!(!written.contains("`define W"), "{written}");
    assert!(read.preprocessed());
    // Given from outside, and `undef.
    let given = creda_verilog::read(
        "t.v",
        "`ifdef FAST\nmodule fast; endmodule\n`endif\n",
        &|_| None,
        &[("FAST", "")],
    );
    assert!(matches!(&given.source.items[0].kind, ItemKind::Module(m) if m.name == "fast"));
    // A `define over lines written back over lines.
    let multi = round("`define TWO(a) \\\n  (a + \\\n   a)\nmodule m; endmodule\n");
    assert!(multi.contains("`define TWO(a) \\\n"), "{multi}");
    assert!(!read_text("t.v", "module m; endmodule\n").preprocessed());
}

#[test]
fn errors_said_where_they_are_and_reading_goes_on() {
    let text = "module m (input a, output y);\n\
                \x20 wire w = a +;\n\
                \x20 assign y = w\n\
                \x20 always @(posedge a) begin\n\
                \x20   x = ;\n\
                \x20 end\n\
                \x20 reg r;\n\
                endmodule\n\
                module n; `NOPE endmodule\n\
                module o; class c; endclass endmodule\n\
                `ifdef A\n";
    let read = read_text("t.v", text);
    assert_eq!(
        read.said(),
        [
            "t.v:2:15: expected a value, not `;`",
            "t.v:4:3: expected `;`, not `always`",
            "t.v:5:9: expected a value, not `;`",
            "t.v:9:11: `NOPE is not defined",
            "t.v:10:11: `class` is not taken",
            "t.v:12:1: `ifdef with no `endif",
        ]
    );
    // The modules are all there, and what was right in them.
    let ItemKind::Module(first) = &read.source.items[0].kind else {
        panic!()
    };
    assert!(
        first
            .items
            .iter()
            .any(|item| matches!(&item.kind, ItemKind::Decl(_)))
    );
    assert_eq!(read.source.items.len(), 3);
    // An unclosed string, a stray character, an unclosed comment.
    let lexed = read_text(
        "t.v",
        "module m; initial $display(\"open);\nwire \u{a7}; endmodule /* open",
    );
    let said = lexed.said();
    assert!(
        said.iter()
            .any(|line| line.starts_with("t.v:1:28: a string is not closed")),
        "{said:?}"
    );
    assert!(
        said.iter()
            .any(|line| line.starts_with("t.v:2:6: `\u{a7}` is not Verilog")),
        "{said:?}"
    );
    assert!(
        said.iter().any(|line| line.contains("`/*` is not closed")),
        "{said:?}"
    );
}

#[test]
fn statements_read_as_what_they_are() {
    let read = read_text(
        "t.v",
        "module m; initial begin a <= #2 b; c = @(posedge d) e; f; g(1); $finish; ++h; end endmodule",
    );
    assert!(read.problems.is_empty(), "{:?}", read.said());
    let ItemKind::Module(module) = &read.source.items[0].kind else {
        panic!()
    };
    let ItemKind::Process { stmt, .. } = &module.items[0].kind else {
        panic!()
    };
    let StmtKind::Block { stmts, .. } = &stmt.kind else {
        panic!()
    };
    let kinds: Vec<&str> = stmts
        .iter()
        .map(|stmt| match &stmt.kind {
            StmtKind::Assign {
                timing: Some(_),
                op,
                ..
            } if op == "<=" => "delayed nonblocking",
            StmtKind::Assign {
                timing: Some(_), ..
            } => "waited blocking",
            StmtKind::Call(expr) => match expr.kind {
                ExprKind::Name(_) => "task",
                ExprKind::Call(..) => "task with arguments",
                ExprKind::System(..) => "system task",
                _ => "other call",
            },
            StmtKind::Step { prefix: true, .. } => "step",
            _ => "other",
        })
        .collect();
    assert_eq!(
        kinds,
        [
            "delayed nonblocking",
            "waited blocking",
            "task",
            "task with arguments",
            "system task",
            "step"
        ]
    );
}

/// An expression with every operation in parentheses: the tree's shape.
fn shape(e: &creda_verilog::ast::Expr) -> String {
    match &e.kind {
        ExprKind::Binary(left, op, right) => format!("({} {op} {})", shape(left), shape(right)),
        ExprKind::Unary(op, inner) => format!("({op}{})", shape(inner)),
        ExprKind::Ternary(cond, yes, no) => {
            format!("({} ? {} : {})", shape(cond), shape(yes), shape(no))
        }
        ExprKind::Paren(inner) => shape(inner),
        _ => creda_verilog::write::expr(e),
    }
}

fn assigned(text: &str) -> String {
    let read = read_text("t.v", &format!("module m; assign y = {text}; endmodule"));
    assert!(read.problems.is_empty(), "{:?}", read.said());
    let ItemKind::Module(module) = &read.source.items[0].kind else {
        panic!()
    };
    let ItemKind::Assign { assigns, .. } = &module.items[0].kind else {
        panic!()
    };
    shape(&assigns[0].1)
}

#[test]
fn operators_bind_as_verilog_says() {
    assert_eq!(
        assigned("a || b && c | d ^ e & f == g < h << i + j * k ** l"),
        "(a || (b && (c | (d ^ (e & (f == (g < (h << (i + (j * (k ** l)))))))))))"
    );
    assert_eq!(
        assigned("a * b + c << d > e != f & g ~^ h | i && j || k"),
        "((((((((((a * b) + c) << d) > e) != f) & g) ~^ h) | i) && j) || k)"
    );
    assert_eq!(assigned("a - b - c"), "((a - b) - c)");
    assert_eq!(assigned("a ? b : c ? d : e"), "(a ? b : (c ? d : e))");
    assert_eq!(assigned("-a + ~&b"), "((-a) + (~&b))");
    assert_eq!(assigned("(a | b) & c"), "((a | b) & c)");
}

#[test]
fn what_would_run_together_kept_apart() {
    // Two operators, a name escaped, arithmetic in brackets.
    let written = round(
        "module m; wire \\a+b ; wire [W- -1:0] w; assign y = - -a + ~ &b + ! !c + \\a+b ; endmodule\n",
    );
    assert!(written.contains("wire \\a+b ;"), "{written}");
    assert!(written.contains("wire [W- -1:0] w;"), "{written}");
    assert!(
        written.contains("assign y = - -a + ~ &b + ! !c + \\a+b ;"),
        "{written}"
    );
}

#[test]
fn comments_at_the_ends_of_lines_stay_there() {
    let written = round(
        "module m;\n\
         \x20 initial begin\n\
         \x20   x = 1; /* one */ /* two */\n\
         \x20   if (a) x = 2; else x = 3; // either\n\
         \x20   if (b)\n\
         \x20     x = 4; // then\n\
         \x20   else\n\
         \x20     x = 5; // else\n\
         \x20 end\n\
         endmodule\n",
    );
    assert_eq!(
        written,
        "module m;\n\
         \x20 initial begin\n\
         \x20   x = 1; /* one */ /* two */\n\
         \x20   if (a)\n\
         \x20     x = 2;\n\
         \x20   else\n\
         \x20     x = 3; // either\n\
         \x20   if (b)\n\
         \x20     x = 4; // then\n\
         \x20   else\n\
         \x20     x = 5; // else\n\
         \x20 end\n\
         endmodule\n"
    );
}

#[test]
fn one_branch_of_an_ifdef_taken() {
    let text = "`ifdef A\nmodule a; endmodule\n`elsif B\nmodule b; endmodule\n`else\nmodule c; endmodule\n`endif\n";
    let names = |defines: &[(&str, &str)]| -> Vec<String> {
        read("t.v", text, &|_| None, defines)
            .source
            .items
            .iter()
            .filter_map(|item| match &item.kind {
                ItemKind::Module(module) => Some(module.name.clone()),
                _ => None,
            })
            .collect()
    };
    assert_eq!(names(&[]), ["c"]);
    assert_eq!(names(&[("B", "")]), ["b"]);
    assert_eq!(names(&[("A", ""), ("B", "")]), ["a"]);
}

#[test]
fn format_lays_out_or_says_why_not() {
    assert_eq!(
        creda_verilog::format("t.v", "module m;wire a;endmodule").unwrap(),
        "module m;\n  wire a;\nendmodule\n"
    );
    assert_eq!(
        creda_verilog::format("t.v", "module m; wire a = ; endmodule").unwrap_err(),
        "t.v:1:20: expected a value, not `;`"
    );
    assert_eq!(
        creda_verilog::format("t.v", "`define W 8\nmodule m; wire [`W-1:0] a; endmodule")
            .unwrap_err(),
        "t.v uses macros or `ifdef: formatted, it would be what they make, so it is left as it is"
    );
}
