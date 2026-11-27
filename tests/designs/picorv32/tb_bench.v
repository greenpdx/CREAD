// Runs fw/bench.S, the benchmark program: a loop that works a checksum
// over a small table. The loop count comes from +loops=<n>, 20 if not
// given, and is read by the program from the input port at 0x10000004.
// The checksum it writes to 0x10000000 must equal expect_bench.log.
//
// The program image comes from +hex=<file>, one 32 bit word per line.
// With +cycles the number of clock cycles is printed at the end; that
// line is not part of the expected output.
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

  // 4 KB of RAM at address 0.
  reg [31:0] ram [0:1023];
  wire [9:0] word = mem_addr[11:2];
  reg [1023:0] hex_file;
  reg [31:0] loops = 20;
  integer cycles = 0;
  integer i;
  initial begin
    for (i = 0; i < 1024; i = i + 1) ram[i] = 32'h00000013; // nop
    if (!$value$plusargs("hex=%s", hex_file)) begin
      $display("no +hex=<file> given");
      $finish;
    end
    $readmemh(hex_file, ram);
    if ($value$plusargs("loops=%d", loops)) begin end
    repeat (4) @(posedge clk);
    #1 resetn = 1;
  end

  always @(posedge clk) begin
    mem_ready <= #1 mem_valid && !mem_ready;
    if (mem_valid && !mem_ready) begin
      if (mem_addr < 32'h1000) begin
        mem_rdata <= #1 ram[word];
        if (mem_wstrb[0]) ram[word][7:0]   <= mem_wdata[7:0];
        if (mem_wstrb[1]) ram[word][15:8]  <= mem_wdata[15:8];
        if (mem_wstrb[2]) ram[word][23:16] <= mem_wdata[23:16];
        if (mem_wstrb[3]) ram[word][31:24] <= mem_wdata[31:24];
      end else if (mem_addr == 32'h10000000 && |mem_wstrb) begin
        $display("OUT %h", mem_wdata);
      end else if (mem_addr == 32'h10000004) begin
        mem_rdata <= #1 loops;
      end
    end
    cycles = cycles + 1;
    if (trap) begin
      $display("TRAP");
      if ($test$plusargs("cycles")) $display("CYCLES %0d", cycles);
      $finish;
    end
  end

  reg [1023:0] vcd_file;
  initial begin
    if ($value$plusargs("vcd=%s", vcd_file)) begin
      $dumpfile(vcd_file);
      $dumpvars(0, tb);
    end
    // No time limit: the run ends when the program traps.
  end
endmodule
