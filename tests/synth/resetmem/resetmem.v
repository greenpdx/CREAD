// Memories a memory cell cannot be: a register file cleared by a reset
// that does not wait for the clock, as a processor's often is, and a
// table written in a block on levels. Yosys makes each registers, a word
// each (`mem2reg`), and so does CReda. A RAM written on the clock alone
// stays a memory.
module resetmem (
  input            clk,
  input            rst_n,
  input            we,
  input      [2:0] waddr,
  input      [7:0] wdata,
  input      [2:0] raddr1,
  input      [2:0] raddr2,
  input      [1:0] sel,
  input      [3:0] v,
  output     [7:0] rdata1,
  output     [7:0] rdata2,
  output     [7:0] first,
  output reg [3:0] picked,
  output     [7:0] ram_out,
  output     [3:0] nibbles_out,
  output     [3:0] nibbles_three
);
  reg [7:0] regs [0:7];
  integer i;
  always @(posedge clk or negedge rst_n)
    if (!rst_n) begin
      for (i = 0; i < 8; i = i + 1) regs[i] <= 8'd0;
    end else if (we && waddr != 3'd0) begin
      regs[waddr] <= wdata;
    end
  assign rdata1 = regs[raddr1];
  assign rdata2 = regs[raddr2];
  assign first = regs[1];

  reg [3:0] table_ [0:3];
  always @* begin
    table_[0] = v;
    table_[1] = ~v;
    table_[2] = v ^ 4'h5;
    table_[3] = {v[1:0], v[3:2]};
    picked = table_[sel];
  end

  // Its words numbered from 2: its addresses are, too.
  reg [3:0] nibbles [2:5];
  always @(posedge clk or negedge rst_n)
    if (!rst_n) begin
      nibbles[2] <= 4'd2; nibbles[3] <= 4'd3; nibbles[4] <= 4'd4; nibbles[5] <= 4'd5;
    end else if (we) begin
      nibbles[waddr] <= wdata[3:0];
      if (waddr == 3'd1) nibbles[3] <= 4'hf;
    end
  assign nibbles_out = nibbles[raddr2];
  assign nibbles_three = nibbles[3];

  reg [7:0] ram [0:7];
  always @(posedge clk) if (we) ram[waddr] <= wdata;
  assign ram_out = ram[raddr1];
endmodule
