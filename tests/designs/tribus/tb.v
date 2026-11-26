// Neither driver, one driver, both agreeing, both fighting, and an
// unknown enable.
`timescale 1ns/1ps
module tb;
  reg [7:0] a, b;
  reg oe_a, oe_b;
  wire [7:0] bus;
  tribus dut (.a(a), .b(b), .oe_a(oe_a), .oe_b(oe_b), .bus(bus));

  task show;
    $display("a=%h b=%h oe_a=%b oe_b=%b bus=%b", a, b, oe_a, oe_b, bus);
  endtask

  reg [1023:0] vcd_file;
  initial begin
    if ($value$plusargs("vcd=%s", vcd_file)) begin
      $dumpfile(vcd_file);
      $dumpvars(0, tb);
    end
    #10 show;
    a = 8'h5a; b = 8'h3c; oe_a = 0; oe_b = 0; #10 show;
    oe_a = 1;              #10 show;
    oe_a = 0; oe_b = 1;    #10 show;
    oe_a = 1;              #10 show;   // fight: X where they differ
    b = 8'h5a;             #10 show;   // both drive the same value
    oe_b = 1'bx;           #10 show;
    oe_a = 0;              #10 show;
    a = 8'bz01x_10zx; oe_a = 1; oe_b = 0; #10 show;
    $finish;
  end
endmodule
