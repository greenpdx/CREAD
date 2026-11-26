`timescale 1ns/1ps
module tb;
  reg clk = 0, en = 0;
  wire [7:0] count;
  wire [3:0] ring, mixed;
  wire flag;
  always #5 clk = ~clk;
  initvals dut (.clk(clk), .en(en), .count(count), .ring(ring), .flag(flag), .mixed(mixed));

  task show;
    $display("count=%h ring=%b flag=%b mixed=%b", count, ring, flag, mixed);
  endtask

  reg [1023:0] vcd_file;
  initial begin
    if ($value$plusargs("vcd=%s", vcd_file)) begin
      $dumpfile(vcd_file);
      $dumpvars(0, tb);
    end
    #2 show;                       // the declared values, before any clock
    repeat (2) @(negedge clk);
    show;                          // held while not enabled
    en = 1;
    repeat (3) begin
      @(negedge clk);
      show;
    end
    en = 0;
    @(negedge clk);
    show;
    $finish;
  end
endmodule
