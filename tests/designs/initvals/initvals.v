// Registers that get their starting values from their declarations and
// have no reset. Without those values they would stay unknown forever.
module initvals (
  input            clk,
  input            en,
  output reg [7:0] count = 8'hf0,
  output reg [3:0] ring  = 4'b0001,
  output reg       flag  = 1'b1,
  output reg [3:0] mixed
);
  // Only the low half of this one is given a value. The unknown half
  // rotates through, so it has to be kept as unknown.
  initial mixed[1:0] = 2'b10;

  always @(posedge clk) begin
    if (en) begin
      count <= count + 8'd3;
      ring  <= {ring[2:0], ring[3]};
      flag  <= ~flag;
      mixed <= {mixed[2:0], mixed[3]};
    end
  end
endmodule
