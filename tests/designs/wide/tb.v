`timescale 1ns/1ps
module tb;
  reg clk = 0, rst = 1;
  reg [63:0] a = 0, b = 0;
  reg [6:0] amount = 0;
  wire [127:0] acc, product, shifted_left, shifted_right, shifted_arith;
  wire acc_less, acc_less_signed, parity, all_ones;
  wire [7:0] top_byte;
  always #5 clk = ~clk;
  wide dut (.clk(clk), .rst(rst), .a(a), .b(b), .amount(amount), .acc(acc), .product(product),
            .shifted_left(shifted_left), .shifted_right(shifted_right), .shifted_arith(shifted_arith),
            .acc_less(acc_less), .acc_less_signed(acc_less_signed), .parity(parity),
            .all_ones(all_ones), .top_byte(top_byte));

  reg [1023:0] vcd_file;
  initial begin
    if ($value$plusargs("vcd=%s", vcd_file)) begin
      $dumpfile(vcd_file);
      $dumpvars(0, tb);
    end
  end

  task step(input [63:0] next_a, input [63:0] next_b, input [6:0] next_amount);
    begin
      a = next_a; b = next_b; amount = next_amount;
      #1 $display("a=%h b=%h amount=%0d", a, b, amount);
      $display("  product=%h", product);
      $display("  left=%h right=%h", shifted_left, shifted_right);
      $display("  arith=%h all_ones=%b", shifted_arith, all_ones);
      @(negedge clk);
      $display("  acc=%h less=%b less_signed=%b parity=%b top=%h", acc, acc_less, acc_less_signed, parity, top_byte);
    end
  endtask

  initial begin
    @(negedge clk);
    rst = 0;
    step(64'h0000000000000003, 64'h0000000000000005, 7'd0);
    step(64'hffffffffffffffff, 64'hffffffffffffffff, 7'd1);     // the largest product
    step(64'h123456789abcdef0, 64'h8000000000000001, 7'd63);
    step(64'h123456789abcdef0, 64'h8000000000000001, 7'd64);    // across the word boundary
    step(64'hdeadbeefcafef00d, 64'hf000000000000000, 7'd100);
    step(64'h0000000000000001, 64'h7fffffffffffffff, 7'd127);
    $finish;
  end
endmodule
