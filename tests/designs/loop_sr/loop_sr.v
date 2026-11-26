// An SR latch from two NOR gates: a combinational loop.
// No testbench yet; it is simulated once the event engine exists.
module loop_sr (
  input  s,
  input  r,
  output q,
  output qn
);
  assign q  = ~(r | qn);
  assign qn = ~(s | q);
endmodule
