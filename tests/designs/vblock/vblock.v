// Two of the memory of store.v, written together: the second is given
// every word inverted. In tests/projects/vblock this module is drawn,
// and the two memories are a Verilog block placed twice.
module vblock (
  input        clk,
  input        we,
  input  [1:0] waddr,
  input  [7:0] wdata,
  input  [1:0] raddr,
  output [7:0] first,
  output [7:0] second
);
  wire [7:0] inverted = ~wdata;
  store #(.W(8)) a (.clk(clk), .we(we), .waddr(waddr), .wdata(wdata),    .raddr(raddr), .rdata(first));
  store #(.W(8)) b (.clk(clk), .we(we), .waddr(waddr), .wdata(inverted), .raddr(raddr), .rdata(second));
endmodule
