// Two unrelated clocks. Side A counts and hands each fourth count to side
// B by toggling a request line; B brings the request through two flops,
// and takes the value when it sees the request change.
module two_clocks (
  input            clk_a,
  input            clk_b,
  input            arst_n,
  output reg [7:0] count_a,
  output reg [7:0] held_a,
  output reg       request,
  output reg [1:0] sync_b,
  output reg       seen_b,
  output reg [7:0] taken_b,
  output reg [3:0] transfers_b
);
  always @(posedge clk_a or negedge arst_n)
    if (!arst_n) begin
      count_a <= 8'd0;
      held_a <= 8'd0;
      request <= 1'b0;
    end else begin
      count_a <= count_a + 8'd1;
      if (count_a[1:0] == 2'b11) begin
        held_a <= count_a;
        request <= ~request;
      end
    end

  always @(posedge clk_b or negedge arst_n)
    if (!arst_n) begin
      sync_b <= 2'b00;
      seen_b <= 1'b0;
      taken_b <= 8'd0;
      transfers_b <= 4'd0;
    end else begin
      sync_b <= {sync_b[0], request};
      seen_b <= sync_b[1];
      if (sync_b[1] != seen_b) begin
        taken_b <= held_a;
        transfers_b <= transfers_b + 4'd1;
      end
    end
endmodule
