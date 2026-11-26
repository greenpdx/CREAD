// Two instances of one parameterized module at different widths, with a
// port tied to constants and wires that pass straight through a module.
module addsub #(parameter W = 8) (
  input  [W-1:0] a,
  input  [W-1:0] b,
  input          sub,
  output [W-1:0] y,
  output [W-1:0] a_thru
);
  assign y = sub ? a - b : a + b;
  assign a_thru = a;
endmodule

module hier (
  input            clk,
  input      [7:0] a,
  input      [7:0] b,
  input            sub,
  output reg [7:0] r8,
  output     [3:0] r4,
  output     [7:0] thru,
  output     [3:0] k
);
  wire [7:0] y8;
  wire [3:0] t4;
  addsub #(.W(8)) u8 (.a(a), .b(b), .sub(sub), .y(y8), .a_thru(thru));
  addsub #(.W(4)) u4 (.a(a[7:4]), .b(4'd3), .sub(1'b0), .y(r4), .a_thru(t4));
  assign k = t4;
  always @(posedge clk) r8 <= y8;
endmodule
