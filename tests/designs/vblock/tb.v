`timescale 1ns/1ps
module tb;
  reg clk = 0, we = 0;
  reg [1:0] waddr = 0, raddr = 0;
  reg [7:0] wdata = 0;
  wire [7:0] first, second;
  always #5 clk = ~clk;
  vblock dut (.clk(clk), .we(we), .waddr(waddr), .wdata(wdata), .raddr(raddr), .first(first), .second(second));

  integer i;
  reg [1023:0] vcd_file;
  initial begin
    if ($value$plusargs("vcd=%s", vcd_file)) begin
      $dumpfile(vcd_file);
      $dumpvars(0, tb);
    end
    @(negedge clk);
    // Four words in, each at its own place.
    we = 1;
    for (i = 0; i < 4; i = i + 1) begin
      waddr = i; wdata = 8'h11 * (i + 1) + 8'h05;
      @(negedge clk);
    end
    we = 0;
    // And out again, a cycle after each is asked for.
    for (i = 0; i < 4; i = i + 1) begin
      raddr = i;
      @(negedge clk);
      $display("word %0d: first=%h second=%h", i, first, second);
    end
    // One written over while another is read.
    we = 1; waddr = 2; wdata = 8'hc3; raddr = 1;
    @(negedge clk);
    we = 0; raddr = 2;
    @(negedge clk);
    $display("word 2 again: first=%h second=%h", first, second);
    $finish;
  end
endmodule
