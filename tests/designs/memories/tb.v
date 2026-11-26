`timescale 1ns/1ps
module tb;
  reg clk = 0, we = 0;
  reg [3:0] waddr = 0, raddr = 0;
  reg [7:0] wdata = 0;
  reg [2:0] rom_addr = 0;
  reg [1:0] byte_we = 0;
  reg [15:0] word_in = 0;
  wire [7:0] direct, registered, rom_data;
  wire [15:0] word_out;
  always #5 clk = ~clk;
  memories dut (.clk(clk), .we(we), .waddr(waddr), .wdata(wdata), .raddr(raddr), .direct(direct),
                .registered(registered), .rom_addr(rom_addr), .rom_data(rom_data),
                .byte_we(byte_we), .word_in(word_in), .word_out(word_out));

  reg [1023:0] vcd_file;
  initial begin
    if ($value$plusargs("vcd=%s", vcd_file)) begin
      $dumpfile(vcd_file);
      $dumpvars(0, tb);
    end
  end

  task show;
    $display("raddr=%h direct=%h registered=%h rom[%0d]=%h word=%h", raddr, direct, registered, rom_addr, rom_data, word_out);
  endtask

  integer i;
  initial begin
    @(negedge clk) show;                       // nothing written yet
    for (i = 0; i < 6; i = i + 1) begin        // write 6 bytes
      we = 1; waddr = i; wdata = 8'h10 + i * 7; raddr = i; rom_addr = i;
      @(negedge clk) show;                     // direct sees it, registered is one behind
    end
    we = 0;
    for (i = 0; i < 8; i = i + 1) begin
      raddr = i; rom_addr = 7 - i;
      @(negedge clk) show;
    end
    // Byte writes: low byte, high byte, both, neither.
    waddr = 1; raddr = 1;
    byte_we = 2'b01; word_in = 16'haabb; @(negedge clk) show;
    byte_we = 2'b10; word_in = 16'hccdd; @(negedge clk) show;
    byte_we = 2'b11; word_in = 16'h1234; @(negedge clk) show;
    byte_we = 2'b00; word_in = 16'hffff; @(negedge clk) show;
    $finish;
  end
endmodule
