`timescale 1ns/1ps
module tb;
  reg clk = 0, rst = 0, en = 0;
  reg [7:0] a = 0, b = 0, c = 0;
  reg [2:0] s = 0;
  wire [7:0] and3, or3, xor3, nand3, nor3, xnor3, buffered, shared, sum, negated;
  wire [7:0] left, right, right_signed, chosen, one_of, falling, cleared, held;
  wire [7:0] word_one, word_two, fixed;
  wire [15:0] product, product_signed, padded, padded_signed;
  wire [18:0] joined;
  wire [2:0] highest;
  wire parity, carry, differ, at_most, at_most_signed, any;
  always #5 clk = ~clk;
  parts dut (
    .clk(clk), .rst(rst), .en(en), .a(a), .b(b), .c(c), .s(s),
    .and3(and3), .or3(or3), .xor3(xor3), .nand3(nand3), .nor3(nor3), .xnor3(xnor3),
    .buffered(buffered), .shared(shared), .parity(parity), .sum(sum), .carry(carry),
    .negated(negated), .product(product), .product_signed(product_signed),
    .left(left), .right(right), .right_signed(right_signed),
    .differ(differ), .at_most(at_most), .at_most_signed(at_most_signed),
    .chosen(chosen), .one_of(one_of), .highest(highest), .any(any),
    .falling(falling), .cleared(cleared), .held(held),
    .padded(padded), .padded_signed(padded_signed),
    .word_one(word_one), .word_two(word_two), .fixed(fixed), .joined(joined)
  );

  // Inputs change two units after a falling edge: clear of both edges,
  // since one register here is on each.
  reg [31:0] r = 32'h1234_5678;
  task next;
    begin
      r = r * 32'd1664525 + 32'd1013904223;
      a = r[31:24]; b = r[23:16]; c = r[15:8]; s = r[7:5]; en = r[4];
    end
  endtask
  task show;
    input [8*10-1:0] what;
    begin
      $display("%0s: a=%h b=%h c=%h s=%0d en=%b", what, a, b, c, s, en);
      $display("  gates %h %h %h %h %h %h shared=%h parity=%b", and3, or3, xor3, nand3, nor3, xnor3, shared, parity);
      $display("  sum=%b_%h neg=%h prod=%h %h shifts %h %h %h", carry, sum, negated, product, product_signed, left, right, right_signed);
      $display("  compare %b %b %b chosen=%h one_of=%h highest=%0d any=%b", differ, at_most, at_most_signed, chosen, one_of, highest, any);
      $display("  falling=%h cleared=%h held=%h padded=%h %h joined=%h fixed=%h", falling, cleared, held, padded, padded_signed, joined, fixed);
    end
  endtask

  integer n;
  reg [1023:0] vcd_file;
  initial begin
    if ($value$plusargs("vcd=%s", vcd_file)) begin
      $dumpfile(vcd_file);
      $dumpvars(0, tb);
    end
    // Every word of the memory written, so that what is read is known.
    for (n = 0; n < 8; n = n + 1) begin
      @(negedge clk); #2;
      en = 1; s = n[2:0]; a = 8'h30 + n[7:0] * 8'h11; b = n[7:0]; c = 8'd7 - n[7:0];
    end
    @(negedge clk); #2; show("written");
    for (n = 0; n < 40; n = n + 1) begin
      @(negedge clk); #2; next;
      if (n == 5 || n == 19 || n == 33) begin #1; show("random"); end
    end
    // A reset that acts at once: raised and let go between two edges.
    @(posedge clk); #2; rst = 1;
    #1; $display("reset at once: cleared=%h", cleared);
    rst = 0;
    @(negedge clk); #2; next;
    @(negedge clk); #2; show("after");
    $finish;
  end
endmodule
