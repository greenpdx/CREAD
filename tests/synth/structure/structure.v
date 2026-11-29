// The making of a design: parameters given by name and in order, local
// parameters, constant functions, generate loops, ifs and cases, the
// hierarchy, gates, and nets driven in parts.
module adder #(parameter WIDTH = 4) (input [WIDTH-1:0] a, input [WIDTH-1:0] b, input cin, output [WIDTH-1:0] y, output cout);
  wire [WIDTH:0] carry;
  assign carry[0] = cin;
  genvar k;
  generate
    for (k = 0; k < WIDTH; k = k + 1) begin : bit_
      wire p = a[k] ^ b[k];
      xor (y[k], p, carry[k]);
      assign carry[k + 1] = (a[k] & b[k]) | (p & carry[k]);
    end
  endgenerate
  assign cout = carry[WIDTH];
endmodule

module pick #(parameter N = 4, parameter KIND = 0) (input [N-1:0] x, output [N-1:0] y);
  function automatic integer ones(input integer value);
    integer count, rest;
    begin
      count = 0;
      for (rest = value; rest != 0; rest = rest >> 1)
        count = count + (rest & 1);
      ones = count;
    end
  endfunction
  localparam MASK = (1 << ones(N)) - 1;
  generate
    if (KIND == 0) begin : straight
      assign y = x;
    end else if (KIND == 1) begin : turned
      genvar j;
      for (j = 0; j < N; j = j + 1) begin : each
        assign y[j] = x[N - 1 - j];
      end
    end else begin : masked
      case (N)
        4: assign y = x & MASK[3:0];
        default: assign y = ~x;
      endcase
    end
  endgenerate
endmodule

module structure (
  input  [7:0] a,
  input  [7:0] b,
  input        cin,
  input  [3:0] x,
  output [7:0] sum,
  output       cout,
  output [3:0] same,
  output [3:0] turned,
  output [3:0] masked,
  output [5:0] wide,
  output [2:0] gates,
  output [7:0] split,
  output [3:0] ordered,
  output [1:0] rails
);
  supply1 vdd;
  supply0 gnd;
  assign rails = {vdd, gnd};
  pick #(4, 1) p4 (x, ordered);
  localparam integer HALF = $clog2(256) / 2;
  adder #(.WIDTH(8)) add8 (.a(a), .b(b), .cin(cin), .y(sum), .cout(cout));
  pick #(4, 0) p0 (.x(x), .y(same));
  pick #(.N(4), .KIND(1)) p1 (x, turned);
  pick #(.KIND(2)) p2 (.x(x), .y(masked));
  pick #(.N(6), .KIND(2)) p3 (.x({x, x[1:0]}), .y(wide));
  and g1 (gates[0], a[0], a[1], a[2]);
  nor g2 (gates[1], b[0], b[1]);
  not (gates[2], cin);
  assign {split[HALF+3:HALF], split[HALF-1:0]} = {a[3:0], b[7:4]};
endmodule
