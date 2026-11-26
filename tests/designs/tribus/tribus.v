// Two tristate drivers on one bus.
// No testbench yet; milestone M5 decides how tristate buses are elaborated.
module tribus (
  input  [7:0] a,
  input  [7:0] b,
  input        oe_a,
  input        oe_b,
  output [7:0] bus
);
  assign bus = oe_a ? a : 8'bz;
  assign bus = oe_b ? b : 8'bz;
endmodule
