// Two copies of a detector for the bit sequence 1011, overlapping
// allowed. One resets on the clock, the other at once on a falling reset
// line. Each gives a state output and a pulse on the final bit.
module fsm (
  input            clk,
  input            rst,       // synchronous, active high
  input            arst_n,    // asynchronous, active low
  input            din,
  output reg [1:0] state_s,
  output           found_s,
  output reg [1:0] state_a,
  output           found_a,
  output reg [3:0] count_a
);
  function [1:0] next(input [1:0] state, input bit_in);
    case (state)
      2'd0: next = bit_in ? 2'd1 : 2'd0;   // seen nothing
      2'd1: next = bit_in ? 2'd1 : 2'd2;   // seen 1
      2'd2: next = bit_in ? 2'd3 : 2'd0;   // seen 10
      2'd3: next = bit_in ? 2'd1 : 2'd2;   // seen 101
    endcase
  endfunction

  always @(posedge clk)
    if (rst) state_s <= 2'd0;
    else state_s <= next(state_s, din);
  assign found_s = (state_s == 2'd3) && din;

  always @(posedge clk or negedge arst_n)
    if (!arst_n) begin
      state_a <= 2'd0;
      count_a <= 4'd0;
    end else begin
      state_a <= next(state_a, din);
      if (found_a) count_a <= count_a + 4'd1;
    end
  assign found_a = (state_a == 2'd3) && din;
endmodule
