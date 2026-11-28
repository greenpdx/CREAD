// The modules of the library project, library/, written as Verilog of
// their own and not from the drawings: each is checked against these,
// on every port, through the top, which places every one.

module counter #(parameter WIDTH = 8) (
    input clk, input en, input rst,
    output reg [WIDTH-1:0] q, output wrap, output cout
);
  always @(posedge clk)
    if (rst) q <= 0;
    else if (en) q <= q + 1;
  assign wrap = &q;
  assign cout = en & (&q);
endmodule

module counter_updown #(parameter WIDTH = 8) (
    input clk, input en, input rst, input up, input load, input [WIDTH-1:0] d,
    output reg [WIDTH-1:0] q, output cout
);
  always @(posedge clk)
    if (rst) q <= 0;
    else if (load) q <= d;
    else if (en) q <= up ? q + 1 : q - 1;
  assign cout = en & ~load & (up ? &q : q == 0);
endmodule

module counter_mod #(parameter WIDTH = 8, parameter LIMIT = 9) (
    input clk, input en, input rst,
    output reg [WIDTH-1:0] q, output cout
);
  wire full = q == LIMIT;
  always @(posedge clk)
    if (rst) q <= 0;
    else if (en) q <= full ? 0 : q + 1;
  assign cout = en & full;
endmodule

module clock_divider #(parameter WIDTH = 8, parameter LIMIT = 9) (
    input clk, input rst, output tick
);
  wire [WIDTH-1:0] unused;
  counter_mod #(.WIDTH(WIDTH), .LIMIT(LIMIT)) count (.clk(clk), .en(1'b1), .rst(rst), .q(unused), .cout(tick));
endmodule

module shift_register #(parameter WIDTH = 8, parameter LEFT = 1) (
    input clk, input en, input rst, input din, output reg [WIDTH-1:0] q
);
  always @(posedge clk)
    if (rst) q <= 0;
    else if (en) q <= LEFT ? {q[WIDTH-2:0], din} : {din, q[WIDTH-1:1]};
endmodule

module edge_detect (input clk, input a, output rose);
  reg was;
  always @(posedge clk) was <= a;
  assign rose = a & ~was;
endmodule

module sync (input clk, input a, output reg y);
  reg mid;
  always @(posedge clk) begin
    mid <= a;
    y <= mid;
  end
endmodule

module debounce #(parameter WIDTH = 4) (input clk, input rst, input a, output reg y);
  reg [WIDTH-1:0] count;
  wire differ = a ^ y;
  always @(posedge clk)
    if (rst) begin
      count <= 0;
      y <= 0;
    end else begin
      count <= differ ? count + 1 : 0;
      if (differ & (&count)) y <= a;
    end
endmodule

module t_ff (input clk, input rst, input t, output reg q);
  always @(posedge clk)
    if (rst) q <= 0;
    else q <= q ^ t;
endmodule

module jk_ff (input clk, input rst, input j, input k, output reg q);
  always @(posedge clk)
    if (rst) q <= 0;
    else
      case ({j, k})
        2'b10: q <= 1;
        2'b01: q <= 0;
        2'b11: q <= ~q;
        default: q <= q;
      endcase
endmodule

module sr_ff (input clk, input rst, input s, input r, output reg q);
  always @(posedge clk)
    if (rst) q <= 0;
    else if (r) q <= 0;
    else if (s) q <= 1;
endmodule

module full_adder (input a, input b, input cin, output sum, output cout);
  assign {cout, sum} = a + b + cin;
endmodule

module seven_segment (input [3:0] digit, output [6:0] segments);
  // A table, declared as one: a case statement Yosys makes into a rom of
  // its own, whose place `creda power-up` cannot yet name.
  reg [6:0] pattern [0:15];
  initial begin
    pattern[0] = 7'h3f; pattern[1] = 7'h06; pattern[2] = 7'h5b; pattern[3] = 7'h4f;
    pattern[4] = 7'h66; pattern[5] = 7'h6d; pattern[6] = 7'h7d; pattern[7] = 7'h07;
    pattern[8] = 7'h7f; pattern[9] = 7'h6f; pattern[10] = 7'h77; pattern[11] = 7'h7c;
    pattern[12] = 7'h39; pattern[13] = 7'h5e; pattern[14] = 7'h79; pattern[15] = 7'h71;
  end
  assign segments = pattern[digit];
endmodule

module bcd_counter (input clk, input en, input rst, output reg [3:0] q, output carry);
  always @(posedge clk)
    if (rst) q <= 0;
    else if (en) q <= q == 9 ? 0 : q + 1;
  assign carry = en & (q == 9);
endmodule

module register_file #(parameter WIDTH = 8, parameter ADDR_WIDTH = 3) (
    input clk, input we, input [ADDR_WIDTH-1:0] waddr, input [WIDTH-1:0] wdata,
    input [ADDR_WIDTH-1:0] raddr1, input [ADDR_WIDTH-1:0] raddr2,
    output [WIDTH-1:0] rdata1, output [WIDTH-1:0] rdata2
);
  reg [WIDTH-1:0] words [0:(1 << ADDR_WIDTH) - 1];
  always @(posedge clk) if (we) words[waddr] <= wdata;
  assign rdata1 = words[raddr1];
  assign rdata2 = words[raddr2];
endmodule

module everything (
    input clk, input rst, input en, input up, input load, input [3:0] d,
    input a, input b, input c, input t, input j, input k, input s, input r,
    input [3:0] digit, input we, input [2:0] waddr, input [7:0] wdata,
    input [2:0] raddr1, input [2:0] raddr2,
    output [3:0] count_q, output count_wrap, output count_cout, output [3:0] ud_q, output ud_cout,
    output [3:0] mod_q, output mod_wrap, output tick,
    output [3:0] shl_q, output [3:0] shr_q, output rose, output synced, output steady,
    output t_q, output jk_q, output sr_q, output sum, output carry_out,
    output [6:0] segments, output [3:0] bcd_q, output bcd_carry,
    output [7:0] rdata1, output [7:0] rdata2
);
  counter #(.WIDTH(4)) u_counter (.clk(clk), .en(en), .rst(rst), .q(count_q), .wrap(count_wrap), .cout(count_cout));
  counter_updown #(.WIDTH(4)) u_updown (.clk(clk), .en(en), .rst(rst), .up(up), .load(load), .d(d), .q(ud_q), .cout(ud_cout));
  counter_mod #(.WIDTH(4), .LIMIT(5)) u_mod (.clk(clk), .en(en), .rst(rst), .q(mod_q), .cout(mod_wrap));
  clock_divider #(.WIDTH(4), .LIMIT(2)) u_divider (.clk(clk), .rst(rst), .tick(tick));
  shift_register #(.WIDTH(4), .LEFT(1)) u_shl (.clk(clk), .en(en), .rst(rst), .din(a), .q(shl_q));
  shift_register #(.WIDTH(4), .LEFT(0)) u_shr (.clk(clk), .en(en), .rst(rst), .din(a), .q(shr_q));
  edge_detect u_edge (.clk(clk), .a(a), .rose(rose));
  sync u_sync (.clk(clk), .a(a), .y(synced));
  debounce #(.WIDTH(2)) u_debounce (.clk(clk), .rst(rst), .a(a), .y(steady));
  t_ff u_t (.clk(clk), .rst(rst), .t(t), .q(t_q));
  jk_ff u_jk (.clk(clk), .rst(rst), .j(j), .k(k), .q(jk_q));
  sr_ff u_sr (.clk(clk), .rst(rst), .s(s), .r(r), .q(sr_q));
  full_adder u_adder (.a(a), .b(b), .cin(c), .sum(sum), .cout(carry_out));
  seven_segment u_segments (.digit(digit), .segments(segments));
  bcd_counter u_bcd (.clk(clk), .en(en), .rst(rst), .q(bcd_q), .carry(bcd_carry));
  register_file u_regs (.clk(clk), .we(we), .waddr(waddr), .wdata(wdata), .raddr1(raddr1), .raddr2(raddr2), .rdata1(rdata1), .rdata2(rdata2));
endmodule
