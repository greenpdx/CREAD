`timescale 1ns/1ps
module tb;
  reg clk = 0, rst = 1, sub = 0;
  reg [7:0] d = 0;
  wire [7:0] wide;
  wire [3:0] narrow;
  wire both;
  always #5 clk = ~clk;
  levels dut (.clk(clk), .rst(rst), .d(d), .sub(sub), .wide(wide), .narrow(narrow), .both(both));

  task show;
    input [8*24-1:0] what;
    $display("%0s: wide=%h narrow=%h both=%b", what, wide, narrow, both);
  endtask

  reg [1023:0] vcd_file;
  initial begin
    if ($value$plusargs("vcd=%s", vcd_file)) begin
      $dumpfile(vcd_file);
      $dumpvars(0, tb);
    end
    repeat (2) @(negedge clk);
    show("after reset");
    rst = 0; d = 8'h13;
    repeat (5) @(negedge clk);
    show("five times 13 added");
    sub = 1;
    repeat (2) @(negedge clk);
    show("twice taken away");
    d = 8'h39;
    @(negedge clk);
    show("the rest taken away");
    sub = 0; d = 8'hf5;
    repeat (3) @(negedge clk);
    show("three times f5 added");
    @(negedge clk);
    show("and once more");
    $finish;
  end
endmodule
