`timescale 1ns/1ps
module tb;
  reg [1:0] sel;
  reg [3:0] hot;
  reg [7:0] d0, d1, d2, d3;
  wire [7:0] by_index, by_hot, by_priority, by_array;
  muxes dut (.sel(sel), .hot(hot), .d0(d0), .d1(d1), .d2(d2), .d3(d3),
             .by_index(by_index), .by_hot(by_hot), .by_priority(by_priority), .by_array(by_array));

  reg [1023:0] vcd_file;
  initial begin
    if ($value$plusargs("vcd=%s", vcd_file)) begin
      $dumpfile(vcd_file);
      $dumpvars(0, tb);
    end
  end

  integer i;
  initial begin
    d0 = 8'ha0; d1 = 8'hb1; d2 = 8'hc2; d3 = 8'hd3;
    for (i = 0; i < 4; i = i + 1) begin
      sel = i; hot = 4'b0001 << i;
      #1 $display("sel=%0d hot=%b index=%h hot=%h priority=%h array=%h", sel, hot, by_index, by_hot, by_priority, by_array);
    end
    // No bit, several bits, all bits.
    sel = 2;
    hot = 4'b0000; #1 $display("hot=%b hot=%h priority=%h", hot, by_hot, by_priority);
    hot = 4'b0110; #1 $display("hot=%b hot=%h priority=%h", hot, by_hot, by_priority);
    hot = 4'b1111; #1 $display("hot=%b hot=%h priority=%h", hot, by_hot, by_priority);
    // Data changing under a fixed select.
    hot = 4'b0100; d2 = 8'h5a; #1 $display("d2=%h index=%h hot=%h priority=%h array=%h", d2, by_index, by_hot, by_priority, by_array);
    $finish;
  end
endmodule
