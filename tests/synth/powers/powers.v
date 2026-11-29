// Powers: of a power of two (a shift), to a constant (multiplications),
// and of two values (the power cell itself), signed and not.
module powers (
  input  [2:0]        e,
  input  [3:0]        b,
  input  signed [3:0] s,
  output [7:0]        shifted,
  output [7:0]        squared,
  output [15:0]       raised,
  output signed [7:0] signed_
);
  assign shifted = 2 ** e + 4 ** e[1:0];
  assign squared = b ** 2;
  assign raised = b ** e;
  assign signed_ = s ** 3;
endmodule
