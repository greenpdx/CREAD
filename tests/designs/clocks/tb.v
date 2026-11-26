`timescale 1ns/1ps
module tb;
  reg clk = 0, arst_n = 1;
  // The gating latch is open at time zero, so it must see its enable
  // then. A Verilog latch only looks at its inputs when one changes, and a
  // value given in the declaration is not a change. Assigning after a zero
  // delay is one, made once every block is waiting.
  reg gate_en;
  initial #0 gate_en = 0;
  reg [3:0] d = 0;
  wire half, gated;
  wire [3:0] fast_count, slow_count, slow_sample, slow_fast, gated_count;
  always #5 clk = ~clk;
  clocks dut (.clk(clk), .arst_n(arst_n), .gate_en(gate_en), .d(d), .half(half),
              .fast_count(fast_count), .slow_count(slow_count), .slow_sample(slow_sample),
              .slow_fast(slow_fast), .gated(gated), .gated_count(gated_count));

  reg [1023:0] vcd_file;
  initial begin
    if ($value$plusargs("vcd=%s", vcd_file)) begin
      $dumpfile(vcd_file);
      $dumpvars(0, tb);
    end
  end

  integer i;
  initial begin
    // Reset is asserted by an edge after time zero. Verilog flops react
    // to a reset edge, not its level, so one held from the start would
    // not be seen until the first clock.
    #1 arst_n = 0;
    #11 arst_n = 1;
    for (i = 0; i < 16; i = i + 1) begin
      // Change inputs while the clock is high, clear of every edge. The
      // gate enable only takes effect once the clock has gone low.
      @(posedge clk);
      #2 d = i; gate_en = (i >= 4 && i < 9) || i == 12;
      @(negedge clk);
      #2 $display("fast=%0d half=%b slow=%0d sample=%0d slow_fast=%0d gate_en=%b gated_count=%0d",
                  fast_count, half, slow_count, slow_sample, slow_fast, gate_en, gated_count);
    end
    $finish;
  end
endmodule
