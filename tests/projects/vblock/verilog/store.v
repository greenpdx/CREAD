// A small memory. A word is written on the clock where `we` is high,
// and the word at `raddr` is read on the clock, so it is seen a cycle
// after it is asked for. This is the Verilog that `creda import` brings
// into tests/projects/vblock as a block, with W given as 8.
module store #(parameter W = 4, parameter A = 2) (
  input              clk,
  input              we,
  input      [A-1:0] waddr,
  input      [W-1:0] wdata,
  input      [A-1:0] raddr,
  output reg [W-1:0] rdata
);
  reg [W-1:0] mem [0:(1<<A)-1];
  always @(posedge clk) begin
    if (we) mem[waddr] <= wdata;
    rdata <= mem[raddr];
  end
endmodule
