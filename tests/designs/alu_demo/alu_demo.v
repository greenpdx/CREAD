// The demo the page opens with: a 4-bit ALU whose operation a 4-bit
// counter chooses, so that a and b go through each in turn. mode chooses
// a and b: 0 as typed; 1 counted, b one on after every 16 operations and
// a after every 16 of b; 2 or 3 random, from an LFSR one step on after
// every 16 operations. en stops it all while 0.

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

// Eight bits through all 256 values in an order that looks random: a
// shift register whose new bit is the XOR of bits 7, 5, 4 and 3, inverted
// while the seven low bits are all 0, which puts 0 in its loop.
module lfsr (input clk, input en, input rst, output reg [7:0] q);
  wire fb = ~(q[7] ^ q[5] ^ q[4] ^ q[3] ^ (|q[6:0]));
  always @(posedge clk)
    if (rst) q <= 0;
    else if (en) q <= {q[6:0], fb};
endmodule

module alu_demo (
    input clk, input rst, input en, input [1:0] mode, input [3:0] a, input [3:0] b,
    output [3:0] op, output [3:0] y,
    output zero, output neg, output carry, output overflow
);
  wire ops_wrap, ops_done, b_wrap, b_done, a_wrap, a_cout;
  wire [3:0] count_a, count_b;
  wire [7:0] random;
  counter #(.WIDTH(4)) ops (.clk(clk), .en(en), .rst(rst), .q(op), .wrap(ops_wrap), .cout(ops_done));
  counter #(.WIDTH(4)) count_b_ (.clk(clk), .en(ops_done), .rst(rst), .q(count_b), .wrap(b_wrap), .cout(b_done));
  counter #(.WIDTH(4)) count_a_ (.clk(clk), .en(b_done), .rst(rst), .q(count_a), .wrap(a_wrap), .cout(a_cout));
  lfsr random_ (.clk(clk), .en(ops_done), .rst(rst), .q(random));
  wire [3:0] alu_a = mode == 0 ? a : mode == 1 ? count_a : random[7:4];
  wire [3:0] alu_b = mode == 0 ? b : mode == 1 ? count_b : random[3:0];

  // The ALU of RISC-V at four bits: a shift is by the low two bits of b.
  wire [4:0] sum = {1'b0, alu_a} + {1'b0, alu_b};
  wire [4:0] difference = {1'b0, alu_a} - {1'b0, alu_b};
  reg [3:0] r;
  always @* begin
    case (op)
      4'd0: r = sum[3:0];
      4'd1: r = alu_a << alu_b[1:0];
      4'd2: r = {3'b0, $signed(alu_a) < $signed(alu_b)};
      4'd3: r = {3'b0, alu_a < alu_b};
      4'd4: r = alu_a ^ alu_b;
      4'd5: r = alu_a >> alu_b[1:0];
      4'd6: r = alu_a | alu_b;
      4'd7: r = alu_a & alu_b;
      4'd8: r = difference[3:0];
      4'd13: r = $signed(alu_a) >>> alu_b[1:0];
      4'd9: r = (alu_a << alu_b[1:0]) | (alu_a >> (4 - alu_b[1:0]));
      4'd10: r = $signed(alu_a) < $signed(alu_b) ? alu_a : alu_b;
      4'd11: r = $signed(alu_a) < $signed(alu_b) ? alu_b : alu_a;
      4'd12: r = ~(alu_a ^ alu_b);
      4'd14: r = alu_a | ~alu_b;
      4'd15: r = alu_a & ~alu_b;
      default: r = 0;
    endcase
  end
  assign y = r;
  assign zero = r == 0;
  assign neg = r[3];
  assign carry = op == 4'd0 ? sum[4] : op == 4'd8 ? !difference[4] : 1'b0;
  assign overflow = op == 4'd0 ? (alu_a[3] == alu_b[3]) && (sum[3] != alu_a[3])
                  : op == 4'd8 ? (alu_a[3] != alu_b[3]) && (difference[3] != alu_a[3]) : 1'b0;
endmodule
