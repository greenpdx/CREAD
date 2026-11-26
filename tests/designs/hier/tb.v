`timescale 1ns/1ps
module tb;
  reg clk = 0, sub = 0;
  reg [7:0] a = 0, b = 0;
  wire [7:0] r8, thru;
  wire [3:0] r4, k;
  always #5 clk = ~clk;
  hier dut (.clk(clk), .a(a), .b(b), .sub(sub), .r8(r8), .r4(r4), .thru(thru), .k(k));

  task show;
    $display("a=%h b=%h sub=%b r8=%h r4=%h thru=%h k=%h", a, b, sub, r8, r4, thru, k);
  endtask

  reg [1023:0] vcd_file;
  initial begin
    if ($value$plusargs("vcd=%s", vcd_file)) begin
      $dumpfile(vcd_file);
      $dumpvars(0, tb);
    end
    a = 8'h5a; b = 8'h11; sub = 0; @(negedge clk); show;
    a = 8'h5a; b = 8'h11; sub = 1; @(negedge clk); show;
    a = 8'hf0; b = 8'h20; sub = 0; @(negedge clk); show;
    a = 8'h03; b = 8'hff; sub = 1; @(negedge clk); show;
    $finish;
  end
endmodule
