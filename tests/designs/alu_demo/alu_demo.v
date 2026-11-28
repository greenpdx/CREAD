// The demo the page opens with: a 4-bit ALU whose operation a 4-bit
// counter chooses, so that a and b go through each in turn.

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

module alu_demo (
    input clk, input rst, input [3:0] a, input [3:0] b,
    output [3:0] op, output [3:0] y,
    output zero, output neg, output carry, output overflow
);
  wire wrap, cout;
  counter #(.WIDTH(4)) ops (.clk(clk), .en(1'b1), .rst(rst), .q(op), .wrap(wrap), .cout(cout));

  // The ALU of RISC-V at four bits: a shift is by the low two bits of b.
  wire [4:0] sum = {1'b0, a} + {1'b0, b};
  wire [4:0] difference = {1'b0, a} - {1'b0, b};
  reg [3:0] r;
  always @* begin
    case (op)
      4'd0: r = sum[3:0];
      4'd1: r = a << b[1:0];
      4'd2: r = {3'b0, $signed(a) < $signed(b)};
      4'd3: r = {3'b0, a < b};
      4'd4: r = a ^ b;
      4'd5: r = a >> b[1:0];
      4'd6: r = a | b;
      4'd7: r = a & b;
      4'd8: r = difference[3:0];
      4'd13: r = $signed(a) >>> b[1:0];
      default: r = 0;
    endcase
  end
  assign y = r;
  assign zero = r == 0;
  assign neg = r[3];
  assign carry = op == 4'd0 ? sum[4] : op == 4'd8 ? !difference[4] : 1'b0;
  assign overflow = op == 4'd0 ? (a[3] == b[3]) && (sum[3] != a[3])
                  : op == 4'd8 ? (a[3] != b[3]) && (difference[3] != a[3]) : 1'b0;
endmodule
