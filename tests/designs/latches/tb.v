// The enable and the data never change in the same instant: which value a
// closing latch keeps would then depend on the order of two events.
`timescale 1ns/1ps
module tb;
  reg en, arst_n;
  reg [3:0] d;
  wire [3:0] open_high, open_low, with_reset;
  latches dut (.en(en), .arst_n(arst_n), .d(d), .open_high(open_high), .open_low(open_low),
               .with_reset(with_reset));

  reg [1023:0] vcd_file;
  initial begin
    if ($value$plusargs("vcd=%s", vcd_file)) begin
      $dumpfile(vcd_file);
      $dumpvars(0, tb);
    end
  end

  task show;
    $display("en=%b arst_n=%b d=%h high=%h low=%h reset=%h", en, arst_n, d, open_high, open_low, with_reset);
  endtask

  initial begin
    #1 show;                          // everything unknown
    arst_n = 1; #1 en = 0; #1 d = 4'h3; #1 show;   // low latch follows
    d = 4'h4; #1 show;
    en = 1;   #1 show;                // high latches take 4, low keeps 4
    d = 4'h9; #1 show;                // high latches follow, low holds
    d = 4'hc; #1 show;
    en = 0;   #1 show;                // roles swap
    d = 4'h6; #1 show;
    arst_n = 0; #1 show;              // reset while closed
    en = 1;   #1 show;                // reset wins over the open enable
    arst_n = 1; #1 show;              // released: follows the data again
    en = 1'bx; #1 show;               // an unknown enable holds
    d = 4'h1; #1 show;
    $finish;
  end
endmodule
