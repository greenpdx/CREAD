// A testbench of the parts of Verilog a testbench uses, around the mini
// ALU: played by CReda on the drawn project and by Icarus on the design's
// Verilog, the two must print the same.
`timescale 1ns/1ps
module tb;
  reg [7:0] a = 0, b = 0;
  reg [1:0] op = 0;
  wire [7:0] y;
  wire zero;
  mini_alu dut (.a(a), .b(b), .op(op), .y(y), .zero(zero));

  parameter WIDTH = 8;
  localparam DEPTH = WIDTH * 2;
  integer i, j, k, seed = 11, count;
  reg signed [7:0] s, t;
  reg [15:0] wide;
  reg [0:7] up;
  reg [7:0] mem [0:DEPTH-1];
  reg [3:0] nib;
  reg [8*12-1:0] text;
  time stamp;
  event ready;
  reg flag = 0, done = 0, rise;
  initial begin
    @(posedge rise) $display("rose from x at %0t", $time);
  end

  function [7:0] twice;
    input [7:0] v;
    twice = v << 1;
  endfunction

  function integer sum_to;
    input integer n;
    integer m;
    begin
      sum_to = 0;
      for (m = 1; m <= n; m = m + 1) sum_to = sum_to + m;
    end
  endfunction

  task apply;
    input [7:0] x, z;
    input [1:0] o;
    output [7:0] got;
    begin
      a = x; b = z; op = o;
      #1 got = y;
    end
  endtask

  // Answers `ready` later, and keeps a count on its own.
  initial begin
    @ready;
    #2 flag = 1;
  end
  always @(posedge flag) count = count + 1;

  initial begin
    count = 0;
    // Formats.
    s = -3; t = 5;
    $display("d [%d] [%0d] [%d] [%d] [%5d] [%-5d|] [%05d]", a, a, s, t, t, t, t);
    $display("h [%h] [%0h] [%x] [%3h] b [%b] [%0b] o [%o]", 8'h0f, 8'h0f, 12'habc, 8'h5, 8'h0f, 8'h0f, 8'o17);
    $display("x [%d] [%h] [%b] [%d] [%h]", 8'bx, 8'bx, 4'b1x0z, 4'b1x01, 8'b1x00_0101);
    text = "hello";
    $display("s [%s] [%0s] c [%c] m [%m] %%", text, text, 8'h41);
    $display("t [%t] [%0t] [%d]", $time, $time, $time);
    $display("plain", a, " ", s, " ", 8'bz);
    $displayh("dh ", 8'd255, " ", 4'd9);
    $displayb("db ", 4'd5);
    $write("w1 "); $write("w2"); $write("\n");
    // Arithmetic, signed and not.
    $display("ar %0d %0d %0d %0d %0d %0d", 7 / 2, -7 / 2, 7 % 3, -7 % 3, 2 ** 10, -2 ** 3);
    $display("sg %0d %0d %0d %b %b", s * t, s / 2, s >>> 1, s >> 1, s <<< 2);
    $display("cmp %b %b %b %b %b %b", s < t, $unsigned(s) < t, 8'bx == 8'bx, 8'bx === 8'bx, 4'b10x1 == 4'b0001, 4'b1z == 4'b1z);
    $display("lg %b %b %b %b %b", 1'bx && 1'b0, 1'bx || 1'b1, !8'h0, &4'hf, ^4'b0111);
    $display("bw %b %b %b %b", 8'b0000_xxxx & 8'b0101_0101, 8'b1111_xxxx | 8'b0101_0101, 1'b0 & 1'bx, 1'b1 | 1'bz);
    $display("rem %0d %0d %0d %0d", 7 % -3, -7 % -3, 7 / -2, -8 / 3);
    $display("wide %b %b %b %b", 4'hf == 8'hff, 4'h1 < 8'h10, 8'h10 > 4'h1, 4'hf != 8'h0f);
    wide = 16'hff00 + 8'h01;
    $display("wd %h %h %h %h", wide, {a, 8'hff}, {2{4'h9}}, {s, t} >> 4);
    $display("cond %h %h", 1'b1 ? 8'haa : 8'h55, 1'bx ? 8'hf0 : 8'hff);
    // Selects.
    up = 8'b1000_0001;
    wide = 16'h1234;
    $display("sel %b %b %h %h %h %b", up[0], up[7], wide[7:4], wide[4 +: 8], wide[11 -: 8], up[0:3]);
    i = 3;
    wide[i*4 +: 4] = 4'ha;
    up[2] = 1;
    {nib, a} = 12'hcde;
    $display("asg %h %b %h %h", wide, up, nib, a);
    // Loops, cases, memories.
    for (i = 0; i < DEPTH; i = i + 1) mem[i] = i * 3;
    j = 0;
    while (j < 5) j = j + 2;
    k = 0;
    repeat (4) k = k + 5;
    $display("loop %0d %0d %0d %h %h", j, k, sum_to(10), mem[5], mem[DEPTH]);
    for (i = 0; i < 6; i = i + 1) begin
      nib = i * 5;
      casez (nib)
        4'b0000: $display("cz %0d zero", i);
        4'b1???: $display("cz %0d high", i);
        4'b01?1: $display("cz %0d odd", i);
        default: $display("cz %0d else %b", i, nib);
      endcase
      case (i)
        1, 3: $display("c %0d odd", i);
        default: ;
      endcase
    end
    casex (4'b1x01)
      4'b10x1: $display("cx matched");
      default: $display("cx not");
    endcase
    casez (4'b1x00)
      4'b1000: $display("cz x matched");
      default: $display("cz x not");
    endcase
    // The design, through a task and directly.
    apply(8'd200, 8'd100, 2'd0, nib);
    $display("alu add %0d %0d %b", nib, y, zero);
    apply(8'd5, 8'd5, 2'd1, wide[7:0]);
    $display("alu sub %0d %b", wide[7:0], zero);
    $display("fn %h %0d", twice(8'h41), twice(y));
    a = 8'd9; b = 8'd3; op = 2'd3;
    #1 $display("alu xor %h %b", dut.y, dut.zero);
    // Random numbers.
    for (i = 0; i < 4; i = i + 1) $display("rnd %0d %h %0d", $random(seed), $random(seed), seed);
    $display("rnd %0d", $random);
    // A swap by nonblocking assignments, and an edge from X.
    j = 1; k = 2;
    j <= k; k <= j;
    #0 $display("swap %0d %0d", j, k);
    #1 rise = 1;
    #1;
    // Time: delays, nonblocking, events, waits.
    stamp = $time;
    a <= #5 8'd77;
    b = #2 8'd66;
    $display("at %0t a %0d b %0d", $time, a, b);
    #4 $display("at %0t a %0d", $time, a);
    -> ready;
    wait (flag) $display("flag at %0t count %0d", $time, count);
    $strobe("strobe %0d", a);
    a = 8'd1;
    $monitor("mon a=%0d y=%0d at %0t", a, y, $time);
    #1 a = 8'd2;
    #1 a = 8'd3; b = 8'd0;
    #1 flag = 0;
    #1;
    $display("end %0t since %0d", $time, $time - stamp);
    $finish;
  end
endmodule
