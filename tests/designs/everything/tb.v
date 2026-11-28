`timescale 1ns/1ps
module tb;
  reg clk = 0, rst = 1, en = 0, up = 0, load = 0;
  reg [3:0] d = 0, digit = 0;
  reg a = 0, b = 0, c = 0, t = 0, j = 0, k = 0, s = 0, r = 0, we = 0;
  reg [2:0] waddr = 0, raddr1 = 0, raddr2 = 0;
  reg [7:0] wdata = 0;
  wire [3:0] count_q, ud_q, mod_q, shl_q, shr_q, bcd_q;
  wire [6:0] segments;
  wire [7:0] rdata1, rdata2;
  wire count_wrap, count_cout, ud_cout, mod_wrap, tick, rose, synced, steady, t_q, jk_q, sr_q, sum, carry_out, bcd_carry;
  always #5 clk = ~clk;
  everything dut (
      .clk(clk), .rst(rst), .en(en), .up(up), .load(load), .d(d), .a(a), .b(b), .c(c),
      .t(t), .j(j), .k(k), .s(s), .r(r), .digit(digit), .we(we), .waddr(waddr), .wdata(wdata),
      .raddr1(raddr1), .raddr2(raddr2), .count_q(count_q), .count_wrap(count_wrap), .count_cout(count_cout), .ud_q(ud_q), .ud_cout(ud_cout),
      .mod_q(mod_q), .mod_wrap(mod_wrap), .tick(tick), .shl_q(shl_q), .shr_q(shr_q), .rose(rose),
      .synced(synced), .steady(steady), .t_q(t_q), .jk_q(jk_q), .sr_q(sr_q), .sum(sum),
      .carry_out(carry_out), .segments(segments), .bcd_q(bcd_q), .bcd_carry(bcd_carry),
      .rdata1(rdata1), .rdata2(rdata2));

  integer i, seed;
  reg [1023:0] vcd_file;
  initial begin
    if ($value$plusargs("vcd=%s", vcd_file)) begin
      $dumpfile(vcd_file);
      $dumpvars(0, tb);
    end
    seed = 5;
    // Reset for two clocks, and every register written once.
    @(negedge clk);
    @(negedge clk);
    rst = 0;
    we = 1;
    for (i = 0; i < 8; i = i + 1) begin
      waddr = i; wdata = 8'h21 * i + 8'h03;
      @(negedge clk);
    end
    we = 0;
    // Then everything at random, between the clocks: en mostly on, rst
    // and load seldom, a held for a few cycles at a time.
    for (i = 0; i < 400; i = i + 1) begin
      en = ($random(seed) & 7) != 0;
      rst = ($random(seed) & 63) == 0;
      load = ($random(seed) & 15) == 0;
      up = $random(seed);
      d = $random(seed);
      if (($random(seed) & 3) == 0) a = $random(seed);
      b = $random(seed); c = $random(seed);
      t = $random(seed); j = $random(seed); k = $random(seed);
      s = $random(seed); r = $random(seed);
      digit = $random(seed);
      we = $random(seed); waddr = $random(seed); wdata = $random(seed);
      raddr1 = $random(seed); raddr2 = $random(seed);
      @(negedge clk);
      if (i % 50 == 49)
        $display("%0d: count %h %b updown %h mod %h %b tick %b shifts %h %h edge %b sync %b steady %b ff %b%b%b add %b%b seg %h bcd %h %b regs %h %h carries %b %b",
                 i, count_q, count_wrap, ud_q, mod_q, mod_wrap, tick, shl_q, shr_q, rose, synced, steady,
                 t_q, jk_q, sr_q, carry_out, sum, segments, bcd_q, bcd_carry, rdata1, rdata2, count_cout, ud_cout);
    end
    $finish;
  end
endmodule
