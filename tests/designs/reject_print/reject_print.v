// $display in clocked code becomes a $print cell, which is not
// synthesizable logic and must be refused with a clear message.
module reject_print (
  input       clk,
  input [3:0] d
);
  always @(posedge clk) $display("d=%d", d);
endmodule
