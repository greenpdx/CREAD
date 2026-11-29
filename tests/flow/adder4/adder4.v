module FullAdder (A, B, Cin, Sum, Cout);

input  A, B, Cin;
output Sum, Cout;
wire Carry_1, Carry_2, Sum_1;

assign Sum_1 = A ^ B;
assign Carry_1 = A & B;

assign Sum = Cin ^ Sum_1;
assign Carry_2 = Cin & Sum_1;

or (Cout, Carry_1, Carry_2);

endmodule

module top (
  input wire a0,
  input wire b0,
  input wire cin,
  output wire sum0,
  output wire sum1,
  input wire a1,
  input wire b1,
  input wire a2,
  input wire b2,
  input wire a3,
  input wire b3,
  output wire sum2,
  output wire sum3,
  output wire cout
);

 wire w_1;
 wire w_2;
 wire w_3;

FullAdder blk40_1  (.A(a0), .B(b0), .Cin(cin), .Sum(sum0), .Cout(w_1));
FullAdder blk40_7  (.A(a1), .B(b1), .Cin(w_1), .Sum(sum1), .Cout(w_2));
FullAdder blk40_17 (.A(a2), .B(b2), .Cin(w_2), .Sum(sum2), .Cout(w_3));
FullAdder blk40_18 (.A(a3), .B(b3), .Cin(w_3), .Sum(sum3), .Cout(cout));

endmodule
