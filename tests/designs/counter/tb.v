`timescale 1ns/1ps
module tb;
  reg clk = 0, rst = 1, en = 0;
  wire [7:0] q;
  wire wrap;
  always #5 clk = ~clk;
  counter dut (.clk(clk), .rst(rst), .en(en), .q(q), .wrap(wrap));

  reg [1023:0] vcd_file;
  initial begin
    if ($value$plusargs("vcd=%s", vcd_file)) begin
      $dumpfile(vcd_file);
      $dumpvars(0, tb);
    end
    repeat (2) @(negedge clk);
    rst = 0; en = 1;
    repeat (5) @(negedge clk);
    $display("after 5 enabled cycles q=%0d wrap=%b", q, wrap);
    en = 0;
    repeat (3) @(negedge clk);
    $display("after 3 idle cycles q=%0d wrap=%b", q, wrap);
    en = 1;
    repeat (250) @(negedge clk);
    $display("after 250 more q=%0d wrap=%b", q, wrap);
    @(negedge clk);
    $display("one more q=%0d wrap=%b", q, wrap);
    $finish;
  end
endmodule
