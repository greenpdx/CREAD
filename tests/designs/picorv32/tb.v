// Smoke test: four hand assembled instructions on a 16 word ROM.
//   addi x1, x0, 5
//   addi x2, x1, 7
//   sw   x2, 64(x0)     -> one bus write of 0x0000000c to 0x40
//   ebreak              -> trap
// Lines printed with $display are the expected output in expect.log.
//
// Inputs to the core change 1 ns after the clock edge, never on it, so
// that the recorded waveforms can be replayed without a race.
`timescale 1ns/1ps
module tb;
  reg clk = 0;
  reg resetn = 0;
  always #5 clk = ~clk;

  wire        mem_valid;
  wire        mem_instr;
  wire [31:0] mem_addr;
  wire [31:0] mem_wdata;
  wire [3:0]  mem_wstrb;
  reg         mem_ready = 0;
  reg  [31:0] mem_rdata = 0;
  wire        trap;

  picorv32 dut (
    .clk(clk), .resetn(resetn), .trap(trap),
    .mem_valid(mem_valid), .mem_instr(mem_instr), .mem_ready(mem_ready),
    .mem_addr(mem_addr), .mem_wdata(mem_wdata), .mem_wstrb(mem_wstrb),
    .mem_rdata(mem_rdata),
    .irq(32'b0),
    .pcpi_wr(1'b0), .pcpi_rd(32'b0), .pcpi_wait(1'b0), .pcpi_ready(1'b0),
    .mem_la_read(), .mem_la_write(), .mem_la_addr(), .mem_la_wdata(),
    .mem_la_wstrb(), .pcpi_valid(), .pcpi_insn(), .pcpi_rs1(), .pcpi_rs2(),
    .eoi(), .trace_valid(), .trace_data()
  );

  reg [31:0] rom [0:15];
  integer i;
  initial begin
    rom[0] = 32'h00500093;
    rom[1] = 32'h00708113;
    rom[2] = 32'h04202023;
    rom[3] = 32'h00100073;
    for (i = 4; i < 16; i = i + 1) rom[i] = 32'h00000013; // nop
    repeat (4) @(posedge clk);
    #1 resetn = 1;
  end

  always @(posedge clk) begin
    mem_ready <= #1 mem_valid && !mem_ready;
    if (mem_valid && !mem_ready) begin
      mem_rdata <= #1 rom[mem_addr[5:2]];
      if (|mem_wstrb)
        $display("WRITE addr=%h data=%h t=%0t", mem_addr, mem_wdata, $time);
    end
    if (trap) begin
      $display("TRAP t=%0t", $time);
      $finish;
    end
  end

  reg [1023:0] vcd_file;
  initial begin
    if ($value$plusargs("vcd=%s", vcd_file)) begin
      $dumpfile(vcd_file);
      $dumpvars(0, tb);
    end
    #20000;
    $display("TIMEOUT");
    $finish;
  end
endmodule
