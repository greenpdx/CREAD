// Clocks made inside the design: one divided by two with a flop, and one
// gated with the usual latch and AND gate, so the enable cannot cut a
// clock pulse short.
module clocks (
  input            clk,
  input            arst_n,
  input            gate_en,
  input      [3:0] d,
  output reg       half,
  output reg [3:0] fast_count,
  output reg [3:0] slow_count,
  output reg [3:0] slow_sample,
  output reg [3:0] slow_fast,
  output           gated,
  output reg [3:0] gated_count
);
  always @(posedge clk or negedge arst_n)
    if (!arst_n) begin
      half <= 1'b0;
      fast_count <= 4'd0;
    end else begin
      half <= ~half;
      fast_count <= fast_count + 4'd1;
    end

  // Clocked by the divided clock.
  always @(posedge half or negedge arst_n)
    if (!arst_n) begin
      slow_count <= 4'd0;
      slow_sample <= 4'd0;
      slow_fast <= 4'd0;
    end else begin
      slow_count <= slow_count + 4'd1;
      slow_sample <= d;
      // A flop of the fast clock, sampled by the clock it makes.
      slow_fast <= fast_count;
    end

  reg gate_latch;
  always @* if (!clk) gate_latch = gate_en;
  assign gated = clk & gate_latch;

  always @(posedge gated or negedge arst_n)
    if (!arst_n) gated_count <= 4'd0;
    else gated_count <= gated_count + 4'd1;
endmodule
