// A register file: a memory of 16 words of 8 bits, written on the clock
// and read at two addresses at once. Its first four words are given;
// tests/projects/regfile keeps them in memory/regfile.mem.hex.
module regfile (
    input clk,
    input we,
    input [3:0] waddr,
    input [7:0] wdata,
    input [3:0] raddr,
    input [3:0] raddr2,
    output [7:0] rdata,
    output [7:0] rdata2
);
  reg [7:0] mem [0:15];
  initial begin
    mem[0] = 8'h0f;
    mem[1] = 8'h1e;
    mem[2] = 8'h2d;
    mem[3] = 8'h3c;
  end
  always @(posedge clk) if (we) mem[waddr] <= wdata;
  assign rdata = mem[raddr];
  assign rdata2 = mem[raddr2];
endmodule
