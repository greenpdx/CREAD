// A detector of the bit sequence 1011, overlapping allowed, reset on the
// clock: found is 1 on the last bit. The state machine the browser test
// tests/fsm.mjs draws by hand must behave as this does; its states are
// numbered as they are made there.
module detector (
  input  clk,
  input  rst,
  input  din,
  output found
);
  reg [1:0] state;
  always @(posedge clk)
    if (rst) state <= 2'd0;
    else case (state)
      2'd0: if (din) state <= 2'd1;                      // none
      2'd1: if (!din) state <= 2'd2;                     // one
      2'd2: if (din) state <= 2'd3; else state <= 2'd0;  // one_zero
      2'd3: if (din) state <= 2'd1; else state <= 2'd2;  // one_zero_one
    endcase
  assign found = (state == 2'd3) && din;
endmodule
