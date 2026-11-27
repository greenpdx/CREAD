// Three levels: `levels` holds two `acc`, and each `acc` holds a `step`.
// `acc` and `step` take a width, and are used at 8 bits and at 4, so the
// two instances of each are different inside and carry different values.
module step #(parameter W = 4) (
  input  [W-1:0] a,
  input  [W-1:0] b,
  input          sub,
  output [W-1:0] y
);
  wire [W-1:0] sum = a + b;
  wire [W-1:0] diff = a - b;
  assign y = sub ? diff : sum;
endmodule

// A register that adds `d` to itself, or takes it away, on each clock.
module acc #(parameter W = 4) (
  input              clk,
  input              rst,
  input      [W-1:0] d,
  input              sub,
  output reg [W-1:0] q,
  output             zero
);
  wire [W-1:0] next;
  wire any = |q;
  step #(.W(W)) calc (.a(q), .b(d), .sub(sub), .y(next));
  always @(posedge clk) begin
    if (rst) q <= 0;
    else q <= next;
  end
  assign zero = ~any;
endmodule

module levels (
  input        clk,
  input        rst,
  input  [7:0] d,
  input        sub,
  output [7:0] wide,
  output [3:0] narrow,
  output       both
);
  wire       zero8, zero4;
  wire [3:0] low = d[3:0];
  acc #(.W(8)) big   (.clk(clk), .rst(rst), .d(d),   .sub(sub), .q(wide),   .zero(zero8));
  acc #(.W(4)) little (.clk(clk), .rst(rst), .d(low), .sub(sub), .q(narrow), .zero(zero4));
  assign both = zero8 & zero4;
endmodule
