// A counter with synchronous reset and enable.
module counter #(parameter WIDTH = 8) (
  input clk,
  input rst,
  input en,
  output reg [WIDTH-1:0] q,
  output wrap
);
  assign wrap = &q;
  always @(posedge clk)
    if (rst) q <= 0;
    else if (en) q <= q + 1'b1;
endmodule
