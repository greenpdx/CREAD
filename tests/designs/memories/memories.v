// A RAM read both directly and through a register, a ROM filled in an
// initial block, and a RAM written a byte at a time.
module memories (
  input             clk,
  input             we,
  input      [3:0]  waddr,
  input      [7:0]  wdata,
  input      [3:0]  raddr,
  output     [7:0]  direct,
  output reg [7:0]  registered,
  input      [2:0]  rom_addr,
  output     [7:0]  rom_data,
  input      [1:0]  byte_we,
  input      [15:0] word_in,
  output     [15:0] word_out
);
  reg [7:0] ram [0:15];
  always @(posedge clk) begin
    if (we) ram[waddr] <= wdata;
    registered <= ram[raddr];
  end
  assign direct = ram[raddr];

  reg [7:0] rom [0:7];
  integer i;
  initial for (i = 0; i < 8; i = i + 1) rom[i] = 8'h11 * i + 8'h03;
  assign rom_data = rom[rom_addr];

  reg [15:0] words [0:3];
  always @(posedge clk) begin
    if (byte_we[0]) words[waddr[1:0]][7:0]  <= word_in[7:0];
    if (byte_we[1]) words[waddr[1:0]][15:8] <= word_in[15:8];
  end
  assign word_out = words[raddr[1:0]];
endmodule
