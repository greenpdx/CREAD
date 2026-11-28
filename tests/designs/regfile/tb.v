`timescale 1ns/1ps
module tb;
  reg clk = 0, we = 0;
  reg [3:0] waddr = 0, raddr = 0, raddr2 = 1;
  reg [7:0] wdata = 0;
  wire [7:0] rdata, rdata2;
  always #5 clk = ~clk;
  regfile dut (.clk(clk), .we(we), .waddr(waddr), .wdata(wdata), .raddr(raddr), .raddr2(raddr2), .rdata(rdata), .rdata2(rdata2));

  integer i;
  reg [1023:0] vcd_file;
  initial begin
    if ($value$plusargs("vcd=%s", vcd_file)) begin
      $dumpfile(vcd_file);
      $dumpvars(0, tb);
    end
    // The words its file gives, two at a time.
    @(negedge clk);
    $display("given 0 and 1: %h %h", rdata, rdata2);
    raddr = 2; raddr2 = 3;
    @(negedge clk);
    $display("given 2 and 3: %h %h", rdata, rdata2);
    // A word written in each cycle while two are read: one given, and
    // the one written the cycle before.
    we = 1;
    for (i = 4; i < 8; i = i + 1) begin
      waddr = i; wdata = 8'h10 * i + 8'h01; raddr = i - 4; raddr2 = i - 1;
      @(negedge clk);
      $display("write %0d, read %0d and %0d: %h %h", i, raddr, raddr2, rdata, rdata2);
    end
    // One written over while it and another are read: before the edge
    // the old word, after it the new.
    waddr = 1; wdata = 8'hc3; raddr = 1; raddr2 = 7;
    @(posedge clk);
    #1 $display("1 written over: %h %h", rdata, rdata2);
    @(negedge clk);
    we = 0;
    $display("and kept: %h %h", rdata, rdata2);
    $finish;
  end
endmodule
