`timescale 1ns/1ps
module tb;
  reg clk = 0, rst = 1, arst_n = 1, din = 0;
  wire [1:0] state_s, state_a;
  wire found_s, found_a;
  wire [3:0] count_a;
  always #5 clk = ~clk;
  fsm dut (.clk(clk), .rst(rst), .arst_n(arst_n), .din(din), .state_s(state_s), .found_s(found_s),
           .state_a(state_a), .found_a(found_a), .count_a(count_a));

  reg [1023:0] vcd_file;
  initial begin
    if ($value$plusargs("vcd=%s", vcd_file)) begin
      $dumpfile(vcd_file);
      $dumpvars(0, tb);
    end
  end

  reg [0:23] pattern = 24'b1011_0110_1011_1011_0010_1101;
  integer i;
  initial begin
    // Reset is asserted by an edge after time zero. Verilog flops react
    // to a reset edge, not its level, so one held from the start would
    // not be seen until the first clock.
    #1 arst_n = 0;
    repeat (2) @(negedge clk);
    rst = 0; arst_n = 1;
    for (i = 0; i < 24; i = i + 1) begin
      din = pattern[i];
      #1 $display("bit %0d=%b sync: state=%0d found=%b  async: state=%0d found=%b count=%0d",
                  i, din, state_s, found_s, state_a, found_a, count_a);
      // Halfway through, pull the asynchronous reset between clock edges.
      if (i == 13) begin
        #1 arst_n = 0;
        #1 $display("  async reset: state=%0d count=%0d, sync unaffected: state=%0d", state_a, count_a, state_s);
        #1 arst_n = 1;
      end
      if (i == 17) rst = 1;
      if (i == 18) rst = 0;
      @(negedge clk);
    end
    $finish;
  end
endmodule
