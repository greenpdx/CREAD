// Two tristate drivers on one bus.
// Milestone M5 decides whether the Yosys tribuf pass joins scripts/elab.ys.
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
