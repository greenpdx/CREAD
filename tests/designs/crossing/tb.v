`timescale 1ns/1ps
module tb;
  reg clk = 0, rst = 1, walk = 0;
  wire red, yellow, green, walk_on;
  always #5 clk = ~clk;
  crossing dut (.clk(clk), .rst(rst), .walk(walk), .red(red), .yellow(yellow), .green(green), .walk_on(walk_on));

  reg [1023:0] vcd_file;
  integer i, seed = 3;
  initial begin
    if ($value$plusargs("vcd=%s", vcd_file)) begin
      $dumpfile(vcd_file);
      $dumpvars(0, tb);
    end
    repeat (2) @(negedge clk);
    rst = 0;
    // A walker now and then, holding the button a while.
    for (i = 0; i < 120; i = i + 1) begin
      if (($random(seed) & 7) == 0) walk = !walk;
      @(negedge clk);
      if (i % 10 == 9) $display("%0d: walk %b lights %b%b%b%b", i, walk, red, yellow, green, walk_on);
    end
    $finish;
  end
endmodule
