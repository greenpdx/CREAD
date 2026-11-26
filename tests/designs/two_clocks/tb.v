// The clocks have periods of 10 and 14 ns, and B starts 3 ns late, so no
// rising edge of one ever falls on a rising edge of the other.
`timescale 1ns/1ps
module tb;
  reg clk_a = 0, clk_b = 0, arst_n = 1;
  wire [7:0] count_a, held_a, taken_b;
  wire request, seen_b;
  wire [1:0] sync_b;
  wire [3:0] transfers_b;
  always #5 clk_a = ~clk_a;
  initial #3 forever #7 clk_b = ~clk_b;
  two_clocks dut (.clk_a(clk_a), .clk_b(clk_b), .arst_n(arst_n), .count_a(count_a), .held_a(held_a),
                  .request(request), .sync_b(sync_b), .seen_b(seen_b), .taken_b(taken_b),
                  .transfers_b(transfers_b));

  reg [1023:0] vcd_file;
  initial begin
    if ($value$plusargs("vcd=%s", vcd_file)) begin
      $dumpfile(vcd_file);
      $dumpvars(0, tb);
    end
  end

  initial begin
    // Reset is asserted by an edge after time zero. Verilog flops react
    // to a reset edge, not its level, so one held from the start would
    // not be seen until the first clock.
    #1 arst_n = 0;
    #1 arst_n = 1;
    repeat (30) begin
      @(negedge clk_b);
      #1 $display("t=%0t a: count=%0d held=%0d request=%b  b: sync=%b seen=%b taken=%0d transfers=%0d",
                  $time, count_a, held_a, request, sync_b, seen_b, taken_b, transfers_b);
    end
    $finish;
  end
endmodule
