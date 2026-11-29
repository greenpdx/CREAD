// Every operator of Verilog at widths and signs that differ: what each
// is, worked out as Verilog says, made into cells by CReda and by Yosys
// and proved the same.
module arith (
  input  [7:0]        a,
  input  [3:0]        b,
  input  signed [7:0] s,
  input  signed [3:0] t,
  input  [2:0]        i,
  input               c,
  output [8:0]        sum,
  output [7:0]        diff,
  output [11:0]       prod,
  output [7:0]        quot,
  output [7:0]        rem,
  output signed [7:0] squot,
  output signed [7:0] srem,
  output [7:0]        bits,
  output [7:0]        shifts,
  output signed [7:0] sshift,
  output [13:0]       compares,
  output              offset,
  output [3:0]        offsets,
  output [5:0]        reduced,
  output [7:0]        logic_,
  output [15:0]       joined,
  output [7:0]        chosen,
  output              picked,
  output [2:0]        part,
  output [3:0]        up,
  output signed [11:0] smixed,
  output [11:0]       umixed
);
  wire [0:7] ascending = a;
  assign sum = a + b;
  assign diff = a - b - c;
  assign prod = a * b;
  assign quot = a / (b | 4'd1);
  assign rem = a % (b | 4'd1);
  assign squot = s / (t | 4'sd1);
  assign srem = s % (t | 4'sd1);
  assign bits = (a & {b, b}) | (~a ^ {2{b}}) ~^ a;
  assign shifts = (a << i) ^ (a >> b[1:0]) ^ (a <<< 1);
  assign sshift = s >>> i;
  assign compares = {a < b, a <= b, a > b, a >= b, a == b, a != b, s < t, s >= t, a === {4'd0, b}, s !== 8'sd0,
                     b < a, t > s, b == a, b !== a};
  // A range that does not start at 0, chosen into where it is not known.
  wire [11:4] high = a;
  assign offset = high[i + 4];
  assign offsets = high[i + 5 -: 4];
  assign reduced = {&a, |a, ^a, ~&b, ~|b, ~^b};
  assign logic_ = {!a, a && b, a || c, !(s < 0), 4'b0};
  assign joined = {a, {2{b}}};
  assign chosen = c ? a : (b[0] ? {b, b} : 8'h5a);
  assign picked = a[i];
  assign part = a[i +: 3];
  assign up = ascending[i +: 4];
  assign smixed = s * t + $signed(b) - $signed({1'b0, a});
  assign umixed = s * b + $unsigned(t);
endmodule
