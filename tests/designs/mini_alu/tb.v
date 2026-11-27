`timescale 1ns/1ps
module tb;
  reg [7:0] a, b;
  reg [1:0] op;
  wire [7:0] y;
  wire zero;
  mini_alu dut (.a(a), .b(b), .op(op), .y(y), .zero(zero));

  reg [1023:0] vcd_file;
  initial begin
    if ($value$plusargs("vcd=%s", vcd_file)) begin
      $dumpfile(vcd_file);
      $dumpvars(0, tb);
    end
  end

  integer i, zeros;
  reg [31:0] sum, seed;
  initial begin
    zeros = 0;
    sum = 0;
    seed = 32'h1234_5678;
    // Corners first, then values from a small generator.
    for (i = 0; i < 400; i = i + 1) begin
      #5;
      case (i)
        0: begin a = 8'h00; b = 8'h00; end
        1: begin a = 8'hff; b = 8'h01; end
        2: begin a = 8'h80; b = 8'h80; end
        3: begin a = 8'h55; b = 8'haa; end
        4: begin a = 8'h7f; b = 8'h7f; end
        default: begin
          seed = seed * 32'd1103515245 + 32'd12345;
          a = seed[23:16];
          b = (i % 7 == 0) ? a : seed[15:8];
        end
      endcase
      op = i[1:0];
      #5;
      sum = sum * 31 + {zero, y};
      zeros = zeros + zero;
      if (i < 8)
        $display("a=%h b=%h op=%0d y=%h zero=%b", a, b, op, y, zero);
    end
    $display("checksum %h, zero %0d times", sum, zeros);
    $finish;
  end
endmodule
