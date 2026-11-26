// The ways of choosing one of several values: a full case on a binary
// select, a case on a one-hot select, and an if-else chain where the
// first true condition wins.
module muxes (
  input      [1:0] sel,
  input      [3:0] hot,
  input      [7:0] d0, d1, d2, d3,
  output reg [7:0] by_index,
  output reg [7:0] by_hot,
  output reg [7:0] by_priority,
  output     [7:0] by_array
);
  always @*
    case (sel)
      2'd0: by_index = d0;
      2'd1: by_index = d1;
      2'd2: by_index = d2;
      2'd3: by_index = d3;
    endcase

  always @*
    case (hot)
      4'b0001: by_hot = d0;
      4'b0010: by_hot = d1;
      4'b0100: by_hot = d2;
      4'b1000: by_hot = d3;
      default: by_hot = 8'hee;
    endcase

  always @*
    if (hot[3]) by_priority = d3;
    else if (hot[2]) by_priority = d2;
    else if (hot[1]) by_priority = d1;
    else if (hot[0]) by_priority = d0;
    else by_priority = 8'h00;

  wire [31:0] all = {d3, d2, d1, d0};
  assign by_array = all[sel * 8 +: 8];
endmodule
