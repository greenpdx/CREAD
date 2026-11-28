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
  // The state machines' inputs, and what they give.
  reg walk = 0, can_valid = 0, can_bit = 0, in_valid = 0, out_ready = 0, rx_dv = 0;
  reg uart_start = 0, uart_glitch = 0, uart_read = 0;
  reg [7:0] uart_byte = 0;
  reg spi_start = 0, spi_last = 0;
  reg can_rx = 1, can_tx_bit = 1, can_hard = 1, can_send = 0, can_send_b = 0, can_ext = 0, can_rtr = 0;
  reg [28:0] can_id = 0, can_id_b = 0;
  reg [3:0] can_dlc = 0;
  reg [63:0] can_data = 0;
  reg i2c_go = 0, i2c_cmd_start = 0, i2c_cmd_write = 0, i2c_cmd_read = 0, i2c_cmd_stop = 0, i2c_nack_in = 0;
  reg [1:0] op = 0;
  reg [7:0] rxd = 0, spi_data = 0, spi_reply = 0, i2c_data = 0;
  wire tl_red, tl_yellow, tl_green, tl_cross, found, stuff, pc_write, ir_write, mem_read, mem_write;
  wire reg_write, mem_to_reg, alu_from_imm, branch, in_ready, out_valid, load_main, load_skid, from_skid;
  wire data_valid, sof, eof, eth_error, sclk, mosi, cs_n, spi_busy, spi_done, miso, spi_slave_done;
  wire uart_line, uart_busy, uart_done, uart_avail, uart_ready, uart_frame_err, uart_parity_err, uart_overrun;
  wire scl, sda, i2c_busy, i2c_done, i2c_nack;
  wire [7:0] i2c_data_out;
  wire can_tx, can_value, can_sample, can_bit_start, can_bus, can_busy, can_tx_done, can_acked, can_lost, can_rx_valid;
  wire can_rx_ext, can_rx_rtr;
  wire [28:0] can_rx_id;
  wire [3:0] can_rx_dlc;
  wire [63:0] can_rx_data;
  wire [8:0] can_tec;
  wire can_bus_off;
  wire [7:0] uart_data, spi_data_out, spi_slave_data;
  always #5 clk = ~clk;
  everything dut (
      .clk(clk), .rst(rst), .en(en), .up(up), .load(load), .d(d), .a(a), .b(b), .c(c),
      .t(t), .j(j), .k(k), .s(s), .r(r), .digit(digit), .we(we), .waddr(waddr), .wdata(wdata),
      .raddr1(raddr1), .raddr2(raddr2), .count_q(count_q), .count_wrap(count_wrap), .count_cout(count_cout), .ud_q(ud_q), .ud_cout(ud_cout),
      .mod_q(mod_q), .mod_wrap(mod_wrap), .tick(tick), .shl_q(shl_q), .shr_q(shr_q), .rose(rose),
      .synced(synced), .steady(steady), .t_q(t_q), .jk_q(jk_q), .sr_q(sr_q), .sum(sum),
      .carry_out(carry_out), .segments(segments), .bcd_q(bcd_q), .bcd_carry(bcd_carry),
      .rdata1(rdata1), .rdata2(rdata2),
      .walk(walk), .can_valid(can_valid), .can_bit(can_bit), .op(op), .in_valid(in_valid), .out_ready(out_ready),
      .rx_dv(rx_dv), .rxd(rxd), .uart_start(uart_start), .uart_byte(uart_byte), .uart_glitch(uart_glitch), .uart_read(uart_read), .spi_start(spi_start), .spi_last(spi_last), .spi_data(spi_data), .spi_reply(spi_reply),
      .i2c_go(i2c_go), .i2c_cmd_start(i2c_cmd_start), .i2c_cmd_write(i2c_cmd_write), .i2c_cmd_read(i2c_cmd_read),
      .i2c_cmd_stop(i2c_cmd_stop), .i2c_nack_in(i2c_nack_in), .i2c_data(i2c_data), .can_rx(can_rx), .can_tx_bit(can_tx_bit), .can_hard(can_hard),
      .can_send(can_send), .can_send_b(can_send_b), .can_id_b(can_id_b), .can_id(can_id), .can_ext(can_ext), .can_rtr(can_rtr), .can_dlc(can_dlc), .can_data(can_data),
      .tl_red(tl_red), .tl_yellow(tl_yellow), .tl_green(tl_green), .tl_cross(tl_cross), .found(found), .stuff(stuff),
      .pc_write(pc_write), .ir_write(ir_write), .mem_read(mem_read), .mem_write(mem_write), .reg_write(reg_write),
      .mem_to_reg(mem_to_reg), .alu_from_imm(alu_from_imm), .branch(branch), .in_ready(in_ready), .out_valid(out_valid),
      .load_main(load_main), .load_skid(load_skid), .from_skid(from_skid), .data_valid(data_valid), .sof(sof),
      .eof(eof), .eth_error(eth_error), .uart_line(uart_line), .uart_busy(uart_busy), .uart_done(uart_done),
      .uart_data(uart_data), .uart_avail(uart_avail), .uart_ready(uart_ready), .uart_frame_err(uart_frame_err),
      .uart_parity_err(uart_parity_err), .uart_overrun(uart_overrun),
      .sclk(sclk), .mosi(mosi), .cs_n(cs_n), .spi_busy(spi_busy), .spi_done(spi_done), .spi_data_out(spi_data_out),
      .miso(miso), .spi_slave_done(spi_slave_done), .spi_slave_data(spi_slave_data),
      .scl(scl), .sda(sda), .i2c_busy(i2c_busy), .i2c_done(i2c_done), .i2c_nack(i2c_nack), .i2c_data_out(i2c_data_out),
      .can_tx(can_tx), .can_value(can_value), .can_sample(can_sample), .can_bit_start(can_bit_start),
      .can_bus(can_bus), .can_busy(can_busy), .can_tx_done(can_tx_done), .can_acked(can_acked), .can_lost(can_lost), .can_rx_valid(can_rx_valid),
      .can_rx_id(can_rx_id), .can_rx_ext(can_rx_ext), .can_rx_rtr(can_rx_rtr), .can_rx_dlc(can_rx_dlc), .can_rx_data(can_rx_data),
      .can_tec(can_tec), .can_bus_off(can_bus_off));

  integer i, seed, more = 11, pick;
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
      // The machines' inputs, by a seed of their own: the rest are as
      // they were. Each biased to go where its machine does something:
      // runs of one bit for CAN, 0x55 and 0xd5 for Ethernet, lines held
      // for a while for the UART and SPI.
      walk = ($random(more) & 3) == 0;
      can_valid = ($random(more) & 7) != 0;
      if (($random(more) & 7) == 0) can_bit = $random(more);
      op = $random(more);
      in_valid = $random(more); out_ready = $random(more);
      if (($random(more) & 7) == 0) rx_dv = $random(more);
      pick = $random(more) & 7;
      rxd = pick < 4 ? 8'h55 : pick < 6 ? 8'hd5 : $random(more);
      // Bytes now and then; the line flipped seldom, for the receiver's
      // errors; read mostly soon after.
      uart_start = ($random(more) & 15) == 0; uart_byte = $random(more);
      uart_glitch = ($random(more) & 255) == 0;
      uart_read = ($random(more) & 3) == 0;
      spi_start = ($random(more) & 7) == 0; spi_data = $random(more);
      spi_last = ($random(more) & 3) == 0;
      if (($random(more) & 7) == 0) spi_reply = $random(more);
      // Commands at random, the slave's address in half the bytes.
      // The bus changing now and then, idle now and then.
      if (($random(more) & 15) == 0) can_rx = $random(more);
      can_tx_bit = $random(more);
      if (($random(more) & 63) == 0) can_hard = $random(more);
      // A frame now and then, of any kind.
      can_send = ($random(more) & 63) == 0;
      can_send_b = ($random(more) & 63) == 0;
      if (($random(more) & 7) == 0) can_id_b = $random(more);
      if (!can_busy) begin
        can_id = $random(more); can_ext = $random(more); can_rtr = ($random(more) & 3) == 0;
        can_dlc = $random(more); can_data = {$random(more), $random(more)};
      end
      i2c_go = ($random(more) & 7) == 0;
      {i2c_cmd_start, i2c_cmd_write, i2c_cmd_read, i2c_cmd_stop, i2c_nack_in} = $random(more);
      i2c_data = ($random(more) & 1) ? {7'd66, 1'($random(more))} : $random(more);
      @(negedge clk);
      if (i % 50 == 49)
        $display("%0d: count %h %b updown %h mod %h %b tick %b shifts %h %h edge %b sync %b steady %b ff %b%b%b add %b%b seg %h bcd %h %b regs %h %h carries %b %b",
                 i, count_q, count_wrap, ud_q, mod_q, mod_wrap, tick, shl_q, shr_q, rose, synced, steady,
                 t_q, jk_q, sr_q, carry_out, sum, segments, bcd_q, bcd_carry, rdata1, rdata2, count_cout, ud_cout);
      if (i % 50 == 49)
        $display("    machines: light %b%b%b%b found %b stuff %b cpu %b%b%b%b%b%b%b%b skid %b%b%b%b%b eth %b%b%b%b uart %b%b%b %h %b%b%b%b%b spi %b%b%b%b%b %h %b%b %h i2c %b%b%b%b%b %h can %b%b%b%b %b%b%b%b%b %b %h %b%b %h %h %h %b",
                 tl_red, tl_yellow, tl_green, tl_cross, found, stuff, pc_write, ir_write, mem_read, mem_write,
                 reg_write, mem_to_reg, alu_from_imm, branch, in_ready, out_valid, load_main, load_skid, from_skid,
                 data_valid, sof, eof, eth_error, uart_line, uart_busy, uart_done, uart_data, uart_avail, uart_ready, uart_frame_err, uart_parity_err, uart_overrun, sclk, mosi, cs_n, spi_busy,
                 spi_done, spi_data_out, miso, spi_slave_done, spi_slave_data, scl, sda, i2c_busy, i2c_done, i2c_nack, i2c_data_out, can_tx, can_value, can_sample, can_bit_start,
                 can_bus, can_busy, can_tx_done, can_acked, can_lost, can_rx_valid, can_rx_id, can_rx_ext, can_rx_rtr, can_rx_dlc, can_rx_data, can_tec, can_bus_off);
    end
    $finish;
  end
endmodule
