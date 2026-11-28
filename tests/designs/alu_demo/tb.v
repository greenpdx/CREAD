`timescale 1ns/1ps
module tb;
  reg clk = 0, rst = 1;
  reg [3:0] a = 0, b = 0;
  wire [3:0] op, y;
  wire zero, neg, carry, overflow;
  always #5 clk = ~clk;
  alu_demo dut (.clk(clk), .rst(rst), .a(a), .b(b), .op(op), .y(y),
                .zero(zero), .neg(neg), .carry(carry), .overflow(overflow));

  integer i, seed = 7;
  reg [1023:0] vcd_file;
  initial begin
    if ($value$plusargs("vcd=%s", vcd_file)) begin
      $dumpfile(vcd_file);
      $dumpvars(0, tb);
    end
    @(negedge clk);
    rst = 0;
    // 5 and 3 through every code, then 12 and 7, then words at random.
    a = 5; b = 3;
    for (i = 0; i < 16; i = i + 1) begin
      @(negedge clk);
      $display("5, 3, op %0d: y %h zero %b neg %b carry %b overflow %b", op, y, zero, neg, carry, overflow);
    end
    a = 12; b = 7;
    for (i = 0; i < 16; i = i + 1) begin
      @(negedge clk);
      $display("12, 7, op %0d: y %h zero %b neg %b carry %b overflow %b", op, y, zero, neg, carry, overflow);
    end
    for (i = 0; i < 96; i = i + 1) begin
      a = $random(seed); b = $random(seed);
      @(negedge clk);
      if (i % 16 == 15)
        $display("%h, %h, op %0d: y %h", a, b, op, y);
    end
    $finish;
  end
endmodule
