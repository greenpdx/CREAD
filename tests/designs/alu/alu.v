// Arithmetic with every kind of width and sign handling: carries out of
// the top bit, signed and unsigned comparison, shifts by a variable
// amount, a rotate, a widening multiply, and signed division.
module alu #(parameter W = 16) (
  input      [W-1:0]   a,
  input      [W-1:0]   b,
  input      [3:0]     op,
  output reg [W-1:0]   y,
  output               zero,
  output               negative,
  output reg           carry,
  output reg           overflow,
  output     [W-1:0]   rotated,
  output     [2*W-1:0] product,
  output signed [W-1:0] quotient,
  output signed [W-1:0] remainder
);
  wire [4:0] amount = b[3:0];
  wire signed [W-1:0] sa = a;
  wire signed [W-1:0] sb = b;

  always @* begin
    carry = 1'b0;
    overflow = 1'b0;
    case (op)
      4'd0: begin
        {carry, y} = {1'b0, a} + {1'b0, b};
        overflow = (a[W-1] == b[W-1]) && (y[W-1] != a[W-1]);
      end
      4'd1: begin
        {carry, y} = {1'b0, a} - {1'b0, b};
        overflow = (a[W-1] != b[W-1]) && (y[W-1] != a[W-1]);
      end
      4'd2: y = a & b;
      4'd3: y = a | b;
      4'd4: y = a ^ b;
      4'd5: y = a << amount;
      4'd6: y = a >> amount;
      4'd7: y = sa >>> amount;
      4'd8: y = {{(W-1){1'b0}}, sa < sb};
      4'd9: y = {{(W-1){1'b0}}, a < b};
      4'd10: y = ~a;
      4'd11: y = -a;
      default: y = {W{1'b0}};
    endcase
  end

  assign zero = (y == 0);
  assign negative = y[W-1];
  assign rotated = (a << amount) | (a >> (W - amount));
  assign product = a * b;
  assign quotient = sa / sb;
  assign remainder = sa % sb;
endmodule
