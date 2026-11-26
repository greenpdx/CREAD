// An SR latch from two NOR gates: a combinational loop.
module loop_sr (
  input  s,
  input  r,
  output q,
  output qn
);
  assign q  = ~(r | qn);
  assign qn = ~(s | q);
endmodule
