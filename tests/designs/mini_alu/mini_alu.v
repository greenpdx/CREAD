// A small ALU of four operations and a zero flag: what the starter
// library of the schematic editor can draw. The editor's own drawing of
// it must behave as this does.
module mini_alu #(parameter WIDTH = 8) (
  input  [WIDTH-1:0] a,
  input  [WIDTH-1:0] b,
  input  [1:0]       op,
  output [WIDTH-1:0] y,
  output             zero
);
  wire [WIDTH-1:0] arith = op[0] ? a - b : a + b;
  wire [WIDTH-1:0] bitwise = op[0] ? a ^ b : a & b;
  assign y = op[1] ? bitwise : arith;
  assign zero = (y == {WIDTH{1'b0}});
endmodule
