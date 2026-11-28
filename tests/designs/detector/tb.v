`timescale 1ns/1ps
module tb;
  reg clk = 0, rst = 1, din = 0;
  wire found;
  always #5 clk = ~clk;
  detector dut (.clk(clk), .rst(rst), .din(din), .found(found));

  reg [1023:0] vcd_file;
  initial begin
    if ($value$plusargs("vcd=%s", vcd_file)) begin
      $dumpfile(vcd_file);
      $dumpvars(0, tb);
    end
  end

  reg [0:31] pattern = 32'b1011_0110_1011_1011_0010_1101_1110_1011;
  integer i;
  initial begin
    repeat (2) @(negedge clk);
    rst = 0;
    for (i = 0; i < 32; i = i + 1) begin
      din = pattern[i];
      #1 $display("bit %0d=%b state=%0d found=%b", i, din, dut.state, found);
      // A reset on the clock, partway.
      if (i == 20) rst = 1;
      if (i == 21) rst = 0;
      @(negedge clk);
    end
    $finish;
  end
endmodule
