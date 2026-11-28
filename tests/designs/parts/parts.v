// One of everything the library of phase 5 is to have a block for, each
// on outputs of its own, so that a block drawn later can be held to the
// same reference: gates of three inputs and their inverses, a buffer,
// two tristate drivers on one bus, parity, an adder with carry in and
// out, negate, multiply both ways, the three shifts, the compares, a
// mux of four, a decoder with enable, a priority encoder, registers on
// the falling edge and with a reset that acts at once, a latch, extend
// both ways, a memory with one write port and two read ports, a memory
// that is only read, and a join of three.
module parts (
  input             clk,
  input             rst,
  input             en,
  input      [7:0]  a,
  input      [7:0]  b,
  input      [7:0]  c,
  input      [2:0]  s,
  output     [7:0]  and3,
  output     [7:0]  or3,
  output     [7:0]  xor3,
  output     [7:0]  nand3,
  output     [7:0]  nor3,
  output     [7:0]  xnor3,
  output     [7:0]  buffered,
  output     [7:0]  shared,
  output            parity,
  output     [7:0]  sum,
  output            carry,
  output     [7:0]  negated,
  output     [15:0] product,
  output     [15:0] product_signed,
  output     [7:0]  left,
  output     [7:0]  right,
  output     [7:0]  right_signed,
  output            differ,
  output            at_most,
  output            at_most_signed,
  output     [7:0]  chosen,
  output     [7:0]  one_of,
  output     [2:0]  highest,
  output            any,
  output reg [7:0]  falling,
  output reg [7:0]  cleared,
  output reg [7:0]  held,
  output     [15:0] padded,
  output     [15:0] padded_signed,
  output     [7:0]  word_one,
  output     [7:0]  word_two,
  output     [7:0]  fixed,
  output     [18:0] joined
);
  // Gates.
  assign and3  = a & b & c;
  assign or3   = a | b | c;
  assign xor3  = a ^ b ^ c;
  assign nand3 = ~(a & b & c);
  assign nor3  = ~(a | b | c);
  assign xnor3 = ~(a ^ b ^ c);
  assign buffered = a;
  wire [7:0] bus;
  assign bus = en ? a : 8'bz;
  assign bus = en ? 8'bz : b;
  assign shared = bus;
  assign parity = ^a;

  // Arithmetic.
  assign {carry, sum} = a + b + en;
  assign negated = -a;
  assign product = a * b;
  assign product_signed = $signed(a) * $signed(b);
  assign left = a << s;
  assign right = a >> s;
  assign right_signed = $signed(a) >>> s;

  // Compare.
  assign differ = a != b;
  assign at_most = a <= b;
  assign at_most_signed = $signed(a) <= $signed(b);

  // Select.
  reg [7:0] picked;
  always @* begin
    case (s[1:0])
      2'd0: picked = a;
      2'd1: picked = b;
      2'd2: picked = c;
      default: picked = ~a;
    endcase
  end
  assign chosen = picked;
  assign one_of = en ? (8'd1 << s) : 8'd0;
  reg [2:0] top;
  integer i;
  always @* begin
    top = 3'd0;
    for (i = 0; i < 8; i = i + 1) if (a[i]) top = i[2:0];
  end
  assign highest = top;
  assign any = |a;

  // Storage.
  always @(negedge clk) falling <= b;
  always @(posedge clk or posedge rst) begin
    if (rst) cleared <= 8'h5a;
    else cleared <= a;
  end
  always @* if (en) held = c;
  reg [7:0] ram [0:7];
  always @(posedge clk) if (en) ram[s] <= a;
  assign word_one = ram[b[2:0]];
  assign word_two = ram[c[2:0]];
  reg [7:0] rom [0:7];
  integer k;
  initial for (k = 0; k < 8; k = k + 1) rom[k] = 8'h21 * k + 8'h07;
  assign fixed = rom[s];

  // Bus.
  assign padded = {8'd0, a};
  assign padded_signed = {{8{a[7]}}, a};
  assign joined = {s, a, b};
endmodule
