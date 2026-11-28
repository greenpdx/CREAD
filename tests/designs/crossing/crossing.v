// A crossing: a traffic light whose timer is a clock divider, both from
// the library, and the walk button. The browser test tests/crossing.mjs
// draws this from a blank project and must behave as it does.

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

module crossing (input clk, input rst, input walk,
                 output red, output yellow, output green, output walk_on);
  wire tick;
  clock_divider #(.WIDTH(4), .LIMIT(3)) divider (.clk(clk), .rst(rst), .tick(tick));
  traffic_light traffic (.clk(clk), .rst(rst), .tick(tick), .walk(walk),
                         .red(red), .yellow(yellow), .green(green), .walk_on(walk_on));
endmodule
