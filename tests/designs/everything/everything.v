// The modules of the library project, library/, written as Verilog of
// their own and not from the drawings: each is checked against these,
// on every port, through the top, which places every one.

module counter #(parameter WIDTH = 8) (
    input clk, input en, input rst,
    output reg [WIDTH-1:0] q, output wrap, output cout
);
  always @(posedge clk)
    if (rst) q <= 0;
    else if (en) q <= q + 1;
  assign wrap = &q;
  assign cout = en & (&q);
endmodule

module counter_updown #(parameter WIDTH = 8) (
    input clk, input en, input rst, input up, input load, input [WIDTH-1:0] d,
    output reg [WIDTH-1:0] q, output cout
);
  always @(posedge clk)
    if (rst) q <= 0;
    else if (load) q <= d;
    else if (en) q <= up ? q + 1 : q - 1;
  assign cout = en & ~load & (up ? &q : q == 0);
endmodule

module counter_mod #(parameter WIDTH = 8, parameter LIMIT = 9) (
    input clk, input en, input rst,
    output reg [WIDTH-1:0] q, output cout
);
  wire full = q == LIMIT;
  always @(posedge clk)
    if (rst) q <= 0;
    else if (en) q <= full ? 0 : q + 1;
  assign cout = en & full;
endmodule

module clock_divider #(parameter WIDTH = 8, parameter LIMIT = 9) (
    input clk, input rst, output tick
);
  wire [WIDTH-1:0] unused;
  counter_mod #(.WIDTH(WIDTH), .LIMIT(LIMIT)) count (.clk(clk), .en(1'b1), .rst(rst), .q(unused), .cout(tick));
endmodule

module shift_register #(parameter WIDTH = 8, parameter LEFT = 1) (
    input clk, input en, input rst, input din, output reg [WIDTH-1:0] q
);
  always @(posedge clk)
    if (rst) q <= 0;
    else if (en) q <= LEFT ? {q[WIDTH-2:0], din} : {din, q[WIDTH-1:1]};
endmodule

module edge_detect (input clk, input a, output rose);
  reg was;
  always @(posedge clk) was <= a;
  assign rose = a & ~was;
endmodule

module sync (input clk, input a, output reg y);
  reg mid;
  always @(posedge clk) begin
    mid <= a;
    y <= mid;
  end
endmodule

module debounce #(parameter WIDTH = 4) (input clk, input rst, input a, output reg y);
  reg [WIDTH-1:0] count;
  wire differ = a ^ y;
  always @(posedge clk)
    if (rst) begin
      count <= 0;
      y <= 0;
    end else begin
      count <= differ ? count + 1 : 0;
      if (differ & (&count)) y <= a;
    end
endmodule

module t_ff (input clk, input rst, input t, output reg q);
  always @(posedge clk)
    if (rst) q <= 0;
    else q <= q ^ t;
endmodule

module jk_ff (input clk, input rst, input j, input k, output reg q);
  always @(posedge clk)
    if (rst) q <= 0;
    else
      case ({j, k})
        2'b10: q <= 1;
        2'b01: q <= 0;
        2'b11: q <= ~q;
        default: q <= q;
      endcase
endmodule

module sr_ff (input clk, input rst, input s, input r, output reg q);
  always @(posedge clk)
    if (rst) q <= 0;
    else if (r) q <= 0;
    else if (s) q <= 1;
endmodule

module full_adder (input a, input b, input cin, output sum, output cout);
  assign {cout, sum} = a + b + cin;
endmodule

module seven_segment (input [3:0] digit, output [6:0] segments);
  // A table, declared as one: a case statement Yosys makes into a rom of
  // its own, whose place `creda power-up` cannot yet name.
  reg [6:0] pattern [0:15];
  initial begin
    pattern[0] = 7'h3f; pattern[1] = 7'h06; pattern[2] = 7'h5b; pattern[3] = 7'h4f;
    pattern[4] = 7'h66; pattern[5] = 7'h6d; pattern[6] = 7'h7d; pattern[7] = 7'h07;
    pattern[8] = 7'h7f; pattern[9] = 7'h6f; pattern[10] = 7'h77; pattern[11] = 7'h7c;
    pattern[12] = 7'h39; pattern[13] = 7'h5e; pattern[14] = 7'h79; pattern[15] = 7'h71;
  end
  assign segments = pattern[digit];
endmodule

module bcd_counter (input clk, input en, input rst, output reg [3:0] q, output carry);
  always @(posedge clk)
    if (rst) q <= 0;
    else if (en) q <= q == 9 ? 0 : q + 1;
  assign carry = en & (q == 9);
endmodule

module register_file #(parameter WIDTH = 8, parameter ADDR_WIDTH = 3) (
    input clk, input we, input [ADDR_WIDTH-1:0] waddr, input [WIDTH-1:0] wdata,
    input [ADDR_WIDTH-1:0] raddr1, input [ADDR_WIDTH-1:0] raddr2,
    output [WIDTH-1:0] rdata1, output [WIDTH-1:0] rdata2
);
  reg [WIDTH-1:0] words [0:(1 << ADDR_WIDTH) - 1];
  always @(posedge clk) if (we) words[waddr] <= wdata;
  assign rdata1 = words[raddr1];
  assign rdata2 = words[raddr2];
endmodule

// ---- State machines: each written here as Verilog commonly is, with a
// state register and case statements or counters, not from its drawing.

// The timing of a CAN bit: a quantum of BRP cycles, a bit of a sync
// quantum, SEG1 quanta and SEG2, the bus sampled at the end of SEG1. rx is
// taken through two registers and looked at once a quantum; a fall, from
// recessive (1) to dominant, while hard is 1 (the bus idle) starts the bit
// again. Otherwise a fall resynchronises, once between sample points and
// only after a recessive sample: in SEG1, late, it lengthens SEG1 by its
// lateness, at most SJW; in SEG2, early, it ends the bit there if SJW is
// enough, else shortens SEG2 by SJW. tx takes tx_bit as each bit starts.
module can_timing #(parameter BRP = 2, parameter SEG1 = 5, parameter SEG2 = 2, parameter SJW = 1) (
    input clk, input rst, input rx, input tx_bit, input hard,
    output reg tx, output reg value, output sample, output bit_start);
  localparam SYNC = 0, PHASE1 = 1, PHASE2 = 2;
  reg r1, line, prev, synced;
  reg [1:0] state, next;
  reg [15:0] div;
  reg [4:0] count, adj, adj_next;
  reg clear, adj_load, sync_set, smp, begin_bit;
  wire tq = div == BRP - 1;
  wire fell = tq && prev && !line;
  wire may = !synced && value;
  always @* begin
    next = state; clear = 0; adj_load = 0; adj_next = 0; sync_set = 0; smp = 0; begin_bit = 0;
    case (state)
      SYNC: if (tq) begin next = PHASE1; clear = 1; end
      PHASE1:
        if (fell && hard) begin clear = 1; adj_load = 1; sync_set = 1; begin_bit = 1; end
        else if (fell && may) begin
          adj_load = 1; adj_next = count + 1 < SJW ? count + 1 : SJW; sync_set = 1;
        end
        else if (tq && count == SEG1 - 1 + adj) begin next = PHASE2; clear = 1; smp = 1; adj_load = 1; end
      PHASE2:
        if (fell && hard) begin next = PHASE1; clear = 1; adj_load = 1; sync_set = 1; begin_bit = 1; end
        else if (fell && may && SEG2 - count <= SJW) begin
          next = PHASE1; clear = 1; adj_load = 1; sync_set = 1; begin_bit = 1;
        end
        else if (fell && may && count + SJW == SEG2 - 1) begin
          next = SYNC; clear = 1; adj_load = 1; sync_set = 1; begin_bit = 1;
        end
        else if (fell && may) begin adj_load = 1; adj_next = SJW; sync_set = 1; end
        else if (tq && count + adj == SEG2 - 1) begin next = SYNC; clear = 1; adj_load = 1; begin_bit = 1; end
      default: next = SYNC;
    endcase
  end
  always @(posedge clk) begin
    if (rst || tq) div <= 0; else div <= div + 1;
    if (rst) begin r1 <= 1; line <= 1; end else begin r1 <= rx; line <= r1; end
    if (rst) prev <= 1; else if (tq) prev <= line;
    if (rst) state <= SYNC; else state <= next;
    if (rst || clear) count <= 0; else if (tq) count <= count + 1;
    if (rst) adj <= 0; else if (adj_load) adj <= adj_next;
    if (rst) synced <= 0; else if (sync_set || smp) synced <= sync_set;
    if (rst) value <= 1; else if (smp) value <= line;
    if (rst) tx <= 1; else if (begin_bit) tx <= tx_bit;
  end
  assign sample = smp;
  assign bit_start = begin_bit;
endmodule

// Green until a walker asks and the timer ticks; then yellow for a tick,
// then red, with the walk light on, for a tick.
module traffic_light (input clk, input rst, input tick, input walk,
                      output red, output yellow, output green, output walk_on);
  localparam GREEN = 2'd0, YELLOW = 2'd1, RED = 2'd2;
  reg [1:0] state;
  always @(posedge clk)
    if (rst) state <= GREEN;
    else case (state)
      GREEN:  if (tick && walk) state <= YELLOW;
      YELLOW: if (tick) state <= RED;
      RED:    if (tick) state <= GREEN;
      default: state <= GREEN;
    endcase
  assign green = state == GREEN;
  assign yellow = state == YELLOW;
  assign red = state == RED;
  assign walk_on = state == RED;
endmodule

// 1011, overlapping allowed: found on its last bit.
module detect_1011 (input clk, input rst, input din, output found);
  reg [1:0] seen;   // 0 nothing, 1 "1", 2 "10", 3 "101"
  always @(posedge clk)
    if (rst) seen <= 0;
    else case (seen)
      0: seen <= din ? 1 : 0;
      1: seen <= din ? 1 : 2;
      2: seen <= din ? 3 : 0;
      3: seen <= din ? 1 : 2;
    endcase
  assign found = seen == 3 && din;
endmodule

// CAN bit stuffing: after five equal bits the next is a stuff bit, of the
// other value, which itself starts a new run. Between frames, with no
// bit valid, it starts again.
module can_stuff (input clk, input rst, input valid, input bit_in, output stuff);
  reg [2:0] count;
  reg last;
  always @(posedge clk)
    if (rst || !valid) begin count <= 0; last <= 0; end
    else begin
      if (count == 5) begin last <= ~last; count <= 1; end
      else if (count != 0 && bit_in == last) count <= count + 1;
      else begin last <= bit_in; count <= 1; end
    end
  assign stuff = count == 5;
endmodule

// The control of a multi-cycle processor, as in the textbooks: fetch,
// decode, then by the opcode an ALU operation, a load, a store or a
// branch, each in the cycles it takes.
module multicycle_control (input clk, input rst, input [1:0] op,
    output pc_write, output ir_write, output mem_read, output mem_write,
    output reg_write, output mem_to_reg, output alu_from_imm, output branch);
  localparam FETCH = 0, DECODE = 1, EXECUTE = 2, ALU_WRITE = 3, ADDRESS = 4,
             READ = 5, LOAD_WRITE = 6, WRITE = 7, BRANCH = 8;
  reg [3:0] state;
  always @(posedge clk)
    if (rst) state <= FETCH;
    else case (state)
      FETCH: state <= DECODE;
      DECODE: case (op)
        2'd0: state <= EXECUTE;
        2'd1, 2'd2: state <= ADDRESS;
        default: state <= BRANCH;
      endcase
      EXECUTE: state <= ALU_WRITE;
      ADDRESS: state <= op == 2'd1 ? READ : WRITE;
      READ: state <= LOAD_WRITE;
      default: state <= FETCH;
    endcase
  assign pc_write = state == FETCH;
  assign ir_write = state == FETCH;
  assign mem_read = state == FETCH || state == READ;
  assign mem_write = state == WRITE;
  assign reg_write = state == ALU_WRITE || state == LOAD_WRITE;
  assign mem_to_reg = state == LOAD_WRITE;
  assign alu_from_imm = state == ADDRESS;
  assign branch = state == BRANCH;
endmodule

// A stage of a pipeline with valid and ready, and a skid register so that
// ready need not wait on what is after it: empty, one held, or two.
module skid_buffer (input clk, input rst, input in_valid, input out_ready,
    output in_ready, output out_valid, output load_main, output load_skid, output from_skid);
  localparam EMPTY = 0, ONE = 1, TWO = 2;
  reg [1:0] state;
  always @(posedge clk)
    if (rst) state <= EMPTY;
    else case (state)
      EMPTY: if (in_valid) state <= ONE;
      ONE: if (out_ready && !in_valid) state <= EMPTY;
           else if (!out_ready && in_valid) state <= TWO;
      TWO: if (out_ready) state <= ONE;
      default: state <= EMPTY;
    endcase
  assign in_ready = state != TWO;
  assign out_valid = state != EMPTY;
  assign load_main = (state == EMPTY && in_valid) || (state == ONE && out_ready && in_valid)
                     || (state == TWO && out_ready);
  assign load_skid = state == ONE && in_valid && !out_ready;
  assign from_skid = state == TWO && out_ready;
endmodule

// The framing of an Ethernet frame received a byte at a time: preamble
// of 0x55, the start of frame 0xd5, then data while rx_dv holds.
module eth_rx (input clk, input rst, input rx_dv, input [7:0] rxd,
    output data_valid, output sof, output eof, output error);
  localparam IDLE = 0, PREAMBLE = 1, DATA = 2, DROP = 3;
  reg [1:0] state;
  always @(posedge clk)
    if (rst) state <= IDLE;
    else case (state)
      IDLE: if (rx_dv && rxd == 8'h55) state <= PREAMBLE;
      PREAMBLE: if (!rx_dv) state <= IDLE;
                else if (rxd == 8'hd5) state <= DATA;
                else if (rxd != 8'h55) state <= DROP;
      DATA: if (!rx_dv) state <= IDLE;
      DROP: if (!rx_dv) state <= IDLE;
    endcase
  assign data_valid = state == DATA && rx_dv;
  assign sof = state == PREAMBLE && rx_dv && rxd == 8'hd5;
  assign eof = state == DATA && !rx_dv;
  assign error = state == PREAMBLE && rx_dv && rxd != 8'hd5 && rxd != 8'h55;
endmodule

// A UART receiver: 16 ticks a bit, from a divider of the clock; the line
// taken through two registers, reset to it idle; the start bit checked at its middle, then
// each bit sampled sixteen ticks on, in its middle; 8 data bits, least
// first, a parity bit if PARITY is 1 (even) or 2 (odd), and STOP stop
// bits. A byte is held in data, avail until read; ready for the first
// cycle it is there; overrun if it comes while the last is unread.
module uart_rx #(parameter DIVIDER = 4, parameter PARITY = 0, parameter STOP = 1) (
    input clk, input rst, input rx, input read,
    output reg [7:0] data, output reg avail, output reg ready,
    output frame_err, output parity_err, output overrun);
  localparam IDLE = 0, START = 1, BITS = 2, PAR = 3, STOP1 = 4, STOP2 = 5;
  reg [15:0] div;
  wire tick = div == DIVIDER - 1;
  always @(posedge clk) if (rst || (tick)) div <= 0; else div <= div + 1;
  // The line through two registers, reset to it idle, at 1.
  reg first, line;
  always @(posedge clk)
    if (rst) begin first <= 1; line <= 1; end
    else begin first <= rx; line <= first; end
  reg [2:0] state;
  reg [3:0] ticks;
  reg [2:0] bits;
  reg [7:0] word;
  reg acc;
  wire sample = tick && ticks == 15;
  wire at_mid = tick && ticks == 7;
  wire clear = state == IDLE || (state == START && at_mid && !line);
  wire shift = state == BITS && sample;
  wire done = sample && line && ((state == STOP1 && STOP != 2) || state == STOP2);
  assign frame_err = sample && !line && (state == STOP1 || state == STOP2);
  assign parity_err = state == PAR && sample && ((acc ^ line) != (PARITY == 2));
  assign overrun = done && avail;
  always @(posedge clk) begin
    if (rst) state <= IDLE;
    else case (state)
      IDLE: if (!line) state <= START;
      START: if (at_mid) state <= line ? IDLE : BITS;
      BITS: if (sample && bits == 7) state <= PARITY != 0 ? PAR : STOP1;
      PAR: if (sample) state <= STOP1;
      STOP1: if (sample) state <= (line && STOP == 2) ? STOP2 : IDLE;
      STOP2: if (sample) state <= IDLE;
      default: state <= IDLE;
    endcase
    if (rst || clear) begin ticks <= 0; bits <= 0; acc <= 0; end
    else begin
      if (tick) ticks <= ticks + 1;
      if (shift) begin bits <= bits + 1; acc <= acc ^ line; end
    end
    if (rst) word <= 0; else if (shift) word <= {line, word[7:1]};
    if (rst) data <= 0; else if (done) data <= word;
    if (rst) ready <= 0; else ready <= done;
    if (rst || read) avail <= 0; else if (done) avail <= 1;
  end
endmodule

// A UART sender of the same frames: start, when not busy, sends data_in;
// done for the cycle it ends.
module uart_tx #(parameter DIVIDER = 4, parameter PARITY = 0, parameter STOP = 1) (
    input clk, input rst, input start, input [7:0] data_in,
    output tx, output busy, output done);
  localparam IDLE = 0, START = 1, BITS = 2, PAR = 3, STOP1 = 4, STOP2 = 5;
  reg [15:0] div;
  wire tick = div == DIVIDER - 1;
  always @(posedge clk) if (rst || tick) div <= 0; else div <= div + 1;
  reg [2:0] state;
  reg [3:0] ticks;
  reg [2:0] bits;
  reg [7:0] word;
  reg pbit;
  wire sample = tick && ticks == 15;
  wire load = state == IDLE && start;
  wire shift = state == BITS && sample;
  assign done = sample && ((state == STOP1 && STOP != 2) || state == STOP2);
  assign busy = state != IDLE;
  assign tx = state == START ? 1'b0 : state == BITS ? word[0] : state == PAR ? pbit : 1'b1;
  always @(posedge clk) begin
    if (rst) state <= IDLE;
    else case (state)
      IDLE: if (start) state <= START;
      START: if (sample) state <= BITS;
      BITS: if (sample && bits == 7) state <= PARITY != 0 ? PAR : STOP1;
      PAR: if (sample) state <= STOP1;
      STOP1: if (sample) state <= STOP == 2 ? STOP2 : IDLE;
      STOP2: if (sample) state <= IDLE;
      default: state <= IDLE;
    endcase
    if (rst || load) begin ticks <= 0; bits <= 0; end
    else begin
      if (tick) ticks <= ticks + 1;
      if (shift) bits <= bits + 1;
    end
    if (rst) word <= 0; else if (load) word <= data_in; else if (shift) word <= {1'b0, word[7:1]};
    if (rst) pbit <= 0; else if (load) pbit <= (^data_in) ^ (PARITY == 2);
  end
endmodule

// An SPI master in any mode: sclk idles at CPOL; CPHA 0 samples on the
// leading edge and changes on the trailing, CPHA 1 the other way. Each
// half of sclk is DIVIDER cycles. LSB 1 sends the least significant bit
// first. start, when not busy, sends data_in and takes a byte in, done
// the cycle after; last, with start, says the byte is the last, and cs_n
// rises after it; else it stays low for the next start.
module spi_master #(parameter DIVIDER = 2, parameter CPOL = 0, parameter CPHA = 0, parameter LSB = 0) (
    input clk, input rst, input start, input last, input [7:0] data_in, input miso,
    output sclk, output reg mosi, output cs_n, output busy, output reg done, output [7:0] data_out);
  localparam IDLE = 0, RUN = 1, WAIT = 2, TAIL = 3, GAP = 4;
  reg [2:0] state;
  reg [15:0] div;
  reg [3:0] halves;
  reg [7:0] word;
  reg last_byte;
  wire load = (state == IDLE || state == WAIT) && start;
  wire tick = div == DIVIDER - 1;
  wire step = state == RUN && tick;
  wire sample = step && halves[0] == CPHA;
  wire setout = step && halves[0] != CPHA;
  wire byte_end = step && halves == 15;
  always @(posedge clk) if (rst || load || tick) div <= 0; else div <= div + 1;
  always @(posedge clk) begin
    if (rst) state <= IDLE;
    else case (state)
      IDLE: if (start) state <= RUN;
      RUN: if (byte_end) state <= last_byte ? TAIL : WAIT;
      WAIT: if (start) state <= RUN;
      TAIL: if (tick) state <= GAP;
      GAP: if (tick) state <= IDLE;
      default: state <= IDLE;
    endcase
    if (rst || load) halves <= 0; else if (step) halves <= halves + 1;
    if (rst) word <= 0;
    else if (load) word <= data_in;
    else if (sample) word <= LSB ? {miso, word[7:1]} : {word[6:0], miso};
    if (rst) mosi <= 0;
    else if (load) mosi <= LSB ? data_in[0] : data_in[7];
    else if (setout) mosi <= LSB ? word[0] : word[7];
    if (rst) last_byte <= 0; else if (load) last_byte <= last;
    if (rst) done <= 0; else done <= byte_end;
  end
  assign sclk = state == RUN ? CPOL ^ halves[0] : CPOL;
  assign cs_n = state == IDLE || state == GAP;
  assign busy = state == RUN || state == TAIL || state == GAP;
  assign data_out = word;
endmodule

// An SPI slave in the same modes, on a clock of its own: sclk, cs_n and
// mosi each through two registers, and an edge of sclk seen by the one
// before. The byte to send, data_in, is taken as cs_n falls and as each
// byte ends; the byte received is in data_out, done the cycle after.
module spi_slave #(parameter CPOL = 0, parameter CPHA = 0, parameter LSB = 0) (
    input clk, input rst, input sclk, input cs_n, input mosi, input [7:0] data_in,
    output reg miso, output reg done, output reg [7:0] data_out);
  localparam IDLE = 0, BITS = 1, NEXT = 2;
  reg s1, s2, prev, c1, c2, m1, m2;
  always @(posedge clk)
    if (rst) begin s1 <= CPOL; s2 <= CPOL; prev <= CPOL; c1 <= 1; c2 <= 1; m1 <= 0; m2 <= 0; end
    else begin s1 <= sclk; s2 <= s1; prev <= s2; c1 <= cs_n; c2 <= c1; m1 <= mosi; m2 <= m1; end
  wire change = s2 != prev;
  wire sample_edge = change && ((s2 ^ CPOL) != CPHA);
  wire setout_edge = change && ((s2 ^ CPOL) == CPHA);
  reg [1:0] state;
  reg [2:0] bits;
  reg [7:0] word;
  wire [7:0] shifted = LSB ? {m2, word[7:1]} : {word[6:0], m2};
  wire load = !c2 && (state == IDLE || (state == NEXT && setout_edge));
  wire sample = state == BITS && sample_edge;
  wire setout = state == BITS && setout_edge;
  wire byte_end = state == BITS && !c2 && sample_edge && bits == 7;
  always @(posedge clk) begin
    if (rst) state <= IDLE;
    else case (state)
      IDLE: if (!c2) state <= BITS;
      BITS: if (c2) state <= IDLE; else if (sample_edge && bits == 7) state <= NEXT;
      NEXT: if (c2) state <= IDLE; else if (setout_edge) state <= BITS;
      default: state <= IDLE;
    endcase
    if (rst || c2) bits <= 0; else if (sample) bits <= bits + 1;
    if (rst) word <= 0; else if (load) word <= data_in; else if (sample) word <= shifted;
    if (rst) miso <= 0;
    else if (load) miso <= LSB ? data_in[0] : data_in[7];
    else if (setout) miso <= LSB ? word[0] : word[7];
    if (rst) data_out <= 0; else if (byte_end) data_out <= shifted;
    if (rst) done <= 0; else done <= byte_end;
  end
endmodule

// An I2C master. Each line is reached through a pad: pulled low where
// scl_low or sda_low is 1, read back as scl_in and sda_in, each through
// two registers. A bit is four quarters of DIVIDER cycles each: scl low,
// high, high, low; sda changes while scl is low and is read at the end
// of the first high quarter, which waits while a slave holds scl low.
// go takes a command, done the cycle after it ends: cmd_start a start
// (repeated if the bus is held), then cmd_write data_in with nack the
// acknowledge not given, or cmd_read a byte into data_out, acknowledged
// unless nack_in; then cmd_stop a stop. Between commands scl is held low.
module i2c_master #(parameter DIVIDER = 4) (
    input clk, input rst, input go, input cmd_start, input cmd_write, input cmd_read, input cmd_stop,
    input nack_in, input [7:0] data_in, input scl_in, input sda_in,
    output scl_low, output sda_low, output busy, output reg done, output reg nack, output [7:0] data_out);
  localparam IDLE = 0, START = 1, WRITE = 2, READ = 3, STOP = 4, WAIT = 5;
  reg [2:0] state;
  reg s1, scl, d1, sda;
  always @(posedge clk)
    if (rst) begin s1 <= 1; scl <= 1; d1 <= 1; sda <= 1; end
    else begin s1 <= scl_in; scl <= s1; d1 <= sda_in; sda <= d1; end
  reg [15:0] div;
  reg [1:0] q;
  reg [3:0] bits;
  reg [7:0] word;
  reg out, f_write, f_read, f_stop, f_nack;
  wire free = state == IDLE || state == WAIT;
  wire load = free && go && (cmd_start || cmd_write || cmd_read || cmd_stop);
  wire tick = div == DIVIDER - 1;
  wire on_byte = state == WRITE || state == READ;
  wire adv = !free && tick && (q != 1 || scl);
  wire sample = on_byte && adv && q == 1 && bits < 8;
  wire ack_sample = state == WRITE && adv && q == 1 && bits == 8;
  wire setout = state == WRITE && adv && q == 3 && bits < 8;
  wire bit_end = on_byte && adv && q == 3;
  // The counts cleared for a command, and after a byte; after a start the
  // quarters wrap to 0 and the bits are 0 already.
  wire fresh = load || (adv && q == 3 && on_byte && bits == 8);
  // done once a command, as its last step ends.
  wire finish = adv && q == 3 && ((on_byte && bits == 8 && !f_stop) || state == STOP || (state == START && !f_write && !f_read));
  always @(posedge clk) if (rst || load || tick) div <= 0; else div <= div + 1;
  always @(posedge clk) begin
    if (rst) state <= IDLE;
    else case (state)
      IDLE, WAIT:
        if (go) begin
          if (cmd_start) state <= START;
          else if (cmd_write) state <= WRITE;
          else if (cmd_read) state <= READ;
          else if (cmd_stop) state <= STOP;
        end
      START: if (adv && q == 3) state <= f_write ? WRITE : f_read ? READ : WAIT;
      WRITE, READ: if (adv && q == 3 && bits == 8) state <= f_stop ? STOP : WAIT;
      STOP: if (adv && q == 3) state <= IDLE;
      default: state <= IDLE;
    endcase
    if (rst || fresh) begin q <= 0; bits <= 0; end
    else begin
      if (adv) q <= q + 1;
      if (bit_end) bits <= bits + 1;
    end
    if (rst) word <= 0; else if (load) word <= data_in; else if (sample) word <= {word[6:0], sda};
    if (rst) out <= 0; else if (load) out <= data_in[7]; else if (setout) out <= word[7];
    if (rst) begin f_write <= 0; f_read <= 0; f_stop <= 0; f_nack <= 0; end
    else if (load) begin f_write <= cmd_write; f_read <= cmd_read; f_stop <= cmd_stop; f_nack <= nack_in; end
    if (rst) nack <= 0; else if (ack_sample) nack <= sda;
    if (rst) done <= 0; else done <= finish;
  end
  assign scl_low = state == WAIT || ((state == START || on_byte) && (q == 0 || q == 3)) || (state == STOP && q == 0);
  assign sda_low = (state == START && q >= 2) || (state == STOP && q <= 1)
      || (state == WRITE && bits != 8 && !out) || (state == READ && bits == 8 && !f_nack);
  assign busy = !free;
  assign data_out = word;
endmodule

// An I2C slave at ADDRESS, of seven bits, on a clock of its own: each line
// through two registers, a start or a stop seen as sda changes while scl
// is high, and the edges of scl. Eight registers of a byte: a write's
// first byte sets the pointer (its low three bits), each byte after it is
// written at the pointer and the pointer steps on; a read sends from the
// pointer, stepping on, while the master acknowledges. Other addresses
// are not acknowledged. After each acknowledge, scl is held low for
// STRETCH cycles.
module i2c_slave #(parameter ADDRESS = 66, parameter STRETCH = 0) (
    input clk, input rst, input scl_in, input sda_in, output scl_low, output reg sda_low);
  localparam IDLE = 0, ADDR = 1, WRITE = 2, READ = 3, IGNORE = 4;
  reg s1, scl, prev_scl, d1, sda, prev_sda;
  always @(posedge clk)
    if (rst) begin s1 <= 1; scl <= 1; prev_scl <= 1; d1 <= 1; sda <= 1; prev_sda <= 1; end
    else begin s1 <= scl_in; scl <= s1; prev_scl <= scl; d1 <= sda_in; sda <= d1; prev_sda <= sda; end
  wire rise = scl && !prev_scl;
  wire fall = !scl && prev_scl;
  wire start_c = scl && prev_scl && prev_sda && !sda;
  wire stop_c = scl && prev_scl && !prev_sda && sda;
  reg [2:0] state;
  reg [3:0] bits;
  reg [7:0] word;
  reg [2:0] pointer;
  reg have_ptr, acked;
  reg [7:0] left;
  wire [7:0] rdata;
  wire match = word[7:1] == ADDRESS;
  wire clear = start_c || stop_c || (fall && bits == 9);
  wire shift = (state == ADDR || state == WRITE || state == READ) && rise && bits < 8;
  wire ack_take = state == READ && rise && bits == 8;
  // What the state and the events do.
  reg [2:0] next;
  reg drive_en, drive, fetch, first, set_ptr, store, stretch;
  always @* begin
    next = state; drive_en = 0; drive = 0; fetch = 0; first = 0; set_ptr = 0; store = 0; stretch = 0;
    if (start_c) begin next = ADDR; drive_en = 1; end
    else if (stop_c && state != IDLE) begin next = IDLE; drive_en = 1; end
    else case (state)
      ADDR:
        if (fall && bits == 8 && !match) next = IGNORE;
        else if (fall && bits == 8) begin drive_en = 1; drive = 1; stretch = 1; end
        else if (fall && bits == 9 && word[0]) begin next = READ; drive_en = 1; drive = !rdata[7]; fetch = 1; end
        else if (fall && bits == 9) begin next = WRITE; drive_en = 1; first = 1; end
      WRITE:
        if (fall && bits == 8 && !have_ptr) begin drive_en = 1; drive = 1; set_ptr = 1; stretch = 1; end
        else if (fall && bits == 8) begin drive_en = 1; drive = 1; store = 1; stretch = 1; end
        else if (fall && bits == 9) drive_en = 1;
      READ:
        if (fall && bits < 8) begin drive_en = 1; drive = !word[7]; end
        else if (fall && bits == 8) drive_en = 1;
        else if (fall && bits == 9 && !acked) next = IGNORE;
        else if (fall && bits == 9) begin drive_en = 1; drive = !rdata[7]; fetch = 1; stretch = 1; end
      IDLE, IGNORE: ;
      default: next = IDLE;
    endcase
  end
  wire [7:0] spare;
  register_file regs (.clk(clk), .we(store), .waddr(pointer), .wdata(word), .raddr1(pointer), .raddr2(pointer),
      .rdata1(rdata), .rdata2(spare));
  always @(posedge clk) begin
    if (rst) state <= IDLE; else state <= next;
    if (rst || clear) bits <= 0; else if (rise) bits <= bits + 1;
    if (rst) word <= 0; else if (fetch) word <= rdata; else if (shift) word <= {word[6:0], sda};
    if (rst) pointer <= 0; else if (set_ptr) pointer <= word[2:0]; else if (store || fetch) pointer <= pointer + 1;
    if (rst) have_ptr <= 0; else if (set_ptr || first) have_ptr <= set_ptr;
    if (rst) acked <= 0; else if (ack_take) acked <= !sda;
    if (rst) sda_low <= 0; else if (drive_en) sda_low <= drive;
    if (rst) left <= 0; else if (stretch) left <= STRETCH; else if (left != 0) left <= left - 1;
  end
  assign scl_low = left != 0;
endmodule

module everything (
    input clk, input rst, input en, input up, input load, input [3:0] d,
    input a, input b, input c, input t, input j, input k, input s, input r,
    input [3:0] digit, input we, input [2:0] waddr, input [7:0] wdata,
    input [2:0] raddr1, input [2:0] raddr2,
    output [3:0] count_q, output count_wrap, output count_cout, output [3:0] ud_q, output ud_cout,
    output [3:0] mod_q, output mod_wrap, output tick,
    output [3:0] shl_q, output [3:0] shr_q, output rose, output synced, output steady,
    output t_q, output jk_q, output sr_q, output sum, output carry_out,
    output [6:0] segments, output [3:0] bcd_q, output bcd_carry,
    output [7:0] rdata1, output [7:0] rdata2,
    input walk, input can_valid, input can_bit, input [1:0] op, input in_valid, input out_ready,
    input rx_dv, input [7:0] rxd, input uart_start, input [7:0] uart_byte, input uart_glitch, input uart_read, input spi_start, input spi_last, input [7:0] spi_data, input [7:0] spi_reply,
    input i2c_go, input i2c_cmd_start, input i2c_cmd_write, input i2c_cmd_read, input i2c_cmd_stop, input i2c_nack_in,
    input [7:0] i2c_data, input can_rx, input can_tx_bit, input can_hard,
    output tl_red, output tl_yellow, output tl_green, output tl_cross, output found, output stuff,
    output pc_write, output ir_write, output mem_read, output mem_write, output reg_write, output mem_to_reg,
    output alu_from_imm, output branch, output in_ready, output out_valid, output load_main, output load_skid,
    output from_skid, output data_valid, output sof, output eof, output eth_error,
    output uart_line, output uart_busy, output uart_done, output [7:0] uart_data, output uart_avail,
    output uart_ready, output uart_frame_err, output uart_parity_err, output uart_overrun,
    output sclk, output mosi, output cs_n, output spi_busy, output spi_done, output [7:0] spi_data_out,
    output miso, output spi_slave_done, output [7:0] spi_slave_data,
    output scl, output sda, output i2c_busy, output i2c_done, output i2c_nack, output [7:0] i2c_data_out,
    output can_tx, output can_value, output can_sample, output can_bit_start
);
  counter #(.WIDTH(4)) u_counter (.clk(clk), .en(en), .rst(rst), .q(count_q), .wrap(count_wrap), .cout(count_cout));
  counter_updown #(.WIDTH(4)) u_updown (.clk(clk), .en(en), .rst(rst), .up(up), .load(load), .d(d), .q(ud_q), .cout(ud_cout));
  counter_mod #(.WIDTH(4), .LIMIT(5)) u_mod (.clk(clk), .en(en), .rst(rst), .q(mod_q), .cout(mod_wrap));
  clock_divider #(.WIDTH(4), .LIMIT(2)) u_divider (.clk(clk), .rst(rst), .tick(tick));
  shift_register #(.WIDTH(4), .LEFT(1)) u_shl (.clk(clk), .en(en), .rst(rst), .din(a), .q(shl_q));
  shift_register #(.WIDTH(4), .LEFT(0)) u_shr (.clk(clk), .en(en), .rst(rst), .din(a), .q(shr_q));
  edge_detect u_edge (.clk(clk), .a(a), .rose(rose));
  sync u_sync (.clk(clk), .a(a), .y(synced));
  debounce #(.WIDTH(2)) u_debounce (.clk(clk), .rst(rst), .a(a), .y(steady));
  t_ff u_t (.clk(clk), .rst(rst), .t(t), .q(t_q));
  jk_ff u_jk (.clk(clk), .rst(rst), .j(j), .k(k), .q(jk_q));
  sr_ff u_sr (.clk(clk), .rst(rst), .s(s), .r(r), .q(sr_q));
  full_adder u_adder (.a(a), .b(b), .cin(c), .sum(sum), .cout(carry_out));
  seven_segment u_segments (.digit(digit), .segments(segments));
  bcd_counter u_bcd (.clk(clk), .en(en), .rst(rst), .q(bcd_q), .carry(bcd_carry));
  register_file u_regs (.clk(clk), .we(we), .waddr(waddr), .wdata(wdata), .raddr1(raddr1), .raddr2(raddr2), .rdata1(rdata1), .rdata2(rdata2));
  traffic_light u_traffic (.clk(clk), .rst(rst), .tick(tick), .walk(walk), .red(tl_red), .yellow(tl_yellow), .green(tl_green), .walk_on(tl_cross));
  detect_1011 u_detect (.clk(clk), .rst(rst), .din(a), .found(found));
  can_stuff u_stuff (.clk(clk), .rst(rst), .valid(can_valid), .bit_in(can_bit), .stuff(stuff));
  multicycle_control u_cpu (.clk(clk), .rst(rst), .op(op), .pc_write(pc_write), .ir_write(ir_write), .mem_read(mem_read),
      .mem_write(mem_write), .reg_write(reg_write), .mem_to_reg(mem_to_reg), .alu_from_imm(alu_from_imm), .branch(branch));
  skid_buffer u_skid (.clk(clk), .rst(rst), .in_valid(in_valid), .out_ready(out_ready), .in_ready(in_ready),
      .out_valid(out_valid), .load_main(load_main), .load_skid(load_skid), .from_skid(from_skid));
  eth_rx u_eth (.clk(clk), .rst(rst), .rx_dv(rx_dv), .rxd(rxd), .data_valid(data_valid), .sof(sof), .eof(eof), .error(eth_error));
  // A sender into a receiver, the line between them flipped where
  // uart_glitch is 1.
  wire uart_wire = uart_line ^ uart_glitch;
  uart_tx #(.DIVIDER(2), .PARITY(1), .STOP(2)) u_uart_tx (.clk(clk), .rst(rst), .start(uart_start), .data_in(uart_byte),
      .tx(uart_line), .busy(uart_busy), .done(uart_done));
  uart_rx #(.DIVIDER(2), .PARITY(1), .STOP(2)) u_uart_rx (.clk(clk), .rst(rst), .rx(uart_wire), .read(uart_read),
      .data(uart_data), .avail(uart_avail), .ready(uart_ready), .frame_err(uart_frame_err),
      .parity_err(uart_parity_err), .overrun(uart_overrun));
  // A master into a slave, in mode 3.
  spi_master #(.DIVIDER(4), .CPOL(1), .CPHA(1)) u_spi (.clk(clk), .rst(rst), .start(spi_start), .last(spi_last),
      .data_in(spi_data), .miso(miso), .sclk(sclk), .mosi(mosi), .cs_n(cs_n), .busy(spi_busy), .done(spi_done),
      .data_out(spi_data_out));
  spi_slave #(.CPOL(1), .CPHA(1)) u_spi_slave (.clk(clk), .rst(rst), .sclk(sclk), .cs_n(cs_n), .mosi(mosi),
      .data_in(spi_reply), .miso(miso), .done(spi_slave_done), .data_out(spi_slave_data));
  // A master and a slave on two lines, each the NOR of what pulls it low.
  wire m_scl_low, m_sda_low, s_scl_low, s_sda_low;
  assign scl = !(m_scl_low || s_scl_low);
  assign sda = !(m_sda_low || s_sda_low);
  i2c_master #(.DIVIDER(3)) u_i2c (.clk(clk), .rst(rst), .go(i2c_go), .cmd_start(i2c_cmd_start), .cmd_write(i2c_cmd_write),
      .cmd_read(i2c_cmd_read), .cmd_stop(i2c_cmd_stop), .nack_in(i2c_nack_in), .data_in(i2c_data), .scl_in(scl),
      .sda_in(sda), .scl_low(m_scl_low), .sda_low(m_sda_low), .busy(i2c_busy), .done(i2c_done), .nack(i2c_nack),
      .data_out(i2c_data_out));
  can_timing #(.BRP(2), .SEG1(4), .SEG2(3), .SJW(2)) u_can_timing (.clk(clk), .rst(rst), .rx(can_rx),
      .tx_bit(can_tx_bit), .hard(can_hard), .tx(can_tx), .value(can_value), .sample(can_sample),
      .bit_start(can_bit_start));
  i2c_slave #(.ADDRESS(66), .STRETCH(5)) u_i2c_slave (.clk(clk), .rst(rst), .scl_in(scl), .sda_in(sda),
      .scl_low(s_scl_low), .sda_low(s_sda_low));
endmodule
