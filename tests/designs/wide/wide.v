// A 128 bit datapath, twice the size of a machine word: an accumulator, a
// multiply to full width, shifts by a variable amount, comparisons and
// reductions.
module wide (
  input              clk,
  input              rst,
  input      [63:0]  a,
  input      [63:0]  b,
  input      [6:0]   amount,
  output reg [127:0] acc,
  output     [127:0] product,
  output     [127:0] shifted_left,
  output     [127:0] shifted_right,
  output     [127:0] shifted_arith,
  output             acc_less,
  output             acc_less_signed,
  output             parity,
  output             all_ones,
  output     [7:0]   top_byte
);
  assign product = a * b;
  wire [127:0] pair = {b, a};
  assign shifted_left = pair << amount;
  assign shifted_right = pair >> amount;
  assign shifted_arith = $signed(pair) >>> amount;

  always @(posedge clk)
    if (rst) acc <= 128'd0;
    else acc <= acc + product + {~b, a};

  assign acc_less = acc < pair;
  assign acc_less_signed = $signed(acc) < $signed(pair);
  assign parity = ^acc;
  assign all_ones = &shifted_arith[127:64];
  assign top_byte = acc[127:120];
endmodule
