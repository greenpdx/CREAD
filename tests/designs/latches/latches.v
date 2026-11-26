// Level sensitive storage: open while the enable is at its active level.
// One opens high, one opens low, one also has a reset that works at once.
module latches (
  input            en,
  input            arst_n,
  input      [3:0] d,
  output reg [3:0] open_high,
  output reg [3:0] open_low,
  output reg [3:0] with_reset
);
  always @* if (en) open_high = d;
  always @* if (!en) open_low = d;
  always @*
    if (!arst_n) with_reset = 4'h0;
    else if (en) with_reset = d;
endmodule
