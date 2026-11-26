`timescale 1ns/1ps
module tb;
  reg [15:0] a, b;
  reg [3:0] op;
  wire [15:0] y, rotated;
  wire zero, negative, carry, overflow;
  wire [31:0] product;
  wire signed [15:0] quotient, remainder;
  alu dut (.a(a), .b(b), .op(op), .y(y), .zero(zero), .negative(negative), .carry(carry),
           .overflow(overflow), .rotated(rotated), .product(product), .quotient(quotient),
           .remainder(remainder));

  reg [1023:0] vcd_file;
  initial begin
    if ($value$plusargs("vcd=%s", vcd_file)) begin
      $dumpfile(vcd_file);
      $dumpvars(0, tb);
    end
  end

  integer i;
  task all_ops;
    begin
      $display("a=%h b=%h rot=%h prod=%h quot=%0d rem=%0d", a, b, rotated, product, quotient, remainder);
      for (i = 0; i < 13; i = i + 1) begin
        op = i;
        #1 $display("  op=%0d y=%h z=%b n=%b c=%b v=%b", op, y, zero, negative, carry, overflow);
      end
    end
  endtask

  initial begin
    op = 0;
    a = 16'h0003; b = 16'h0005; #1 all_ops;
    a = 16'hffff; b = 16'h0001; #1 all_ops;   // carry, wrap to zero
    a = 16'h7fff; b = 16'h0001; #1 all_ops;   // signed overflow
    a = 16'h8000; b = 16'hffff; #1 all_ops;   // most negative by -1
    a = 16'h1234; b = 16'h000c; #1 all_ops;   // shifts and rotate by 12
    a = 16'hfff9; b = 16'h0002; #1 all_ops;   // -7 by 2
    a = 16'h0007; b = 16'hfffe; #1 all_ops;   // 7 by -2
    a = 16'hbeef; b = 16'h0000; #1 all_ops;   // divide by zero
    $finish;
  end
endmodule
