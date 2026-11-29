// Blocks of statements every way a design writes them: blocking and
// nonblocking assignments, a temporary read after it is given a value,
// `if` chains, `case`, `casez` with overlapping items and without,
// full and not full, loops run through, parts given values, a place not
// known, functions and a task run on values, an enable and a reset of
// each kind, and a latch. Power-up values are `tests/designs/initvals`'s,
// checked against references that set them in Yosys's netlist.
module blocks (
  input            clk,
  input            rst,
  input            arst_n,
  input            en,
  input            go,
  input      [1:0] sel,
  input      [2:0] pick,
  input      [7:0] a,
  input      [7:0] b,
  output reg [7:0] acc,
  output reg [7:0] held,
  output reg [7:0] both,
  output reg [3:0] state,
  output reg [7:0] shifted,
  output reg [7:0] chosen,
  output reg [7:0] wild,
  output reg [7:0] overlap,
  output reg [3:0] ones,
  output reg [7:0] parts,
  output reg [7:0] placed,
  output reg [7:0] latched,
  output reg [7:0] loaded,
  output reg [7:0] task_out,
  output reg [3:0] counted,
  output reg       toggled,
  output reg [7:0] first,
  output reg [7:0] cleared,
  output reg [7:0] cased
);
  function [3:0] popcount(input [7:0] value);
    integer k;
    begin
      popcount = 0;
      for (k = 0; k < 8; k = k + 1)
        popcount = popcount + value[k];
    end
  endfunction

  function [7:0] mix(input [7:0] x, input [7:0] y, input [1:0] how);
    case (how)
      2'd0: mix = x + y;
      2'd1: mix = x - y;
      2'd2: mix = x ^ y;
      default: mix = {x[3:0], y[7:4]};
    endcase
  endfunction

  task automatic swap(input [7:0] x, output [7:0] y);
    y = {x[3:0], x[7:4]};
  endtask

  // A synchronous reset and an enable.
  always @(posedge clk)
    if (rst) acc <= 8'd0;
    else if (en) acc <= acc + a;

  // An enable over a reset: the enable must be on for it.
  always @(posedge clk)
    if (en) begin
      if (rst) held <= 8'h55;
      else held <= b;
    end

  // Asynchronous reset, and a value kept while it is on.
  always @(posedge clk or negedge arst_n)
    if (!arst_n) begin
      state <= 4'd1;
    end else begin
      case (state)
        4'd1: if (go) state <= 4'd2;
        4'd2: state <= sel[0] ? 4'd4 : 4'd8;
        4'd4, 4'd8: state <= 4'd1;
        default: state <= 4'd1;
      endcase
      both <= mix(a, b, sel);
    end

  // A temporary read after it is given a value, and a loop.
  always @(posedge clk) begin : shift
    reg [7:0] t;
    integer i;
    t = a;
    for (i = 0; i < 3; i = i + 1)
      if (pick[i]) t = {t[6:0], t[7]};
    shifted <= t;
  end

  // Choices on levels.
  always @* begin
    chosen = 8'h00;
    case (sel)
      2'd0: chosen = a;
      2'd1: chosen = b;
      2'd2: chosen = a & b;
      2'd3: chosen = a | b;
    endcase
  end

  always @*
    casez (pick)
      3'b1??: wild = a;
      3'b01?: wild = b;
      3'b001: wild = ~a;
      default: wild = 8'hff;
    endcase

  always @*
    casez (pick)
      3'b1??: overlap = a;
      3'b?1?: overlap = b;
      3'b??1: overlap = a ^ b;
      default: overlap = 8'h0f;
    endcase

  always @* ones = popcount(a);

  // Parts given values, and a place not known.
  always @* begin
    parts = b;
    parts[3:0] = a[7:4];
    if (go) parts[7] = 1'b0;
    placed = 8'h00;
    placed[pick] = 1'b1;
  end

  // A latch: open while `en` is.
  always @* if (en) latched = a;

  // A reset that loads a value that is not a constant.
  always @(posedge clk or negedge arst_n)
    if (!arst_n) loaded <= b;
    else loaded <= a;

  always @(posedge clk) begin
    swap(a ^ b, task_out);
    if (en) counted <= counted + 4'd1;
    toggled <= rst ? 1'b0 : ~toggled;
  end

  // Overlapping items, the first giving what the default does on some
  // bits: it still comes first.
  always @*
    casez (pick)
      3'b1??: first = {a[7:4], 4'h0};
      3'b?1?: first = b;
      default: first = 8'h00;
    endcase

  // A reset whose constant is the `else`'s.
  always @(posedge clk)
    if (go) cleared <= a;
    else cleared <= 8'd0;

  // A `case` on an edge with no default: kept when no item matches.
  always @(posedge clk)
    case (sel)
      2'd0: cased <= a;
      2'd2: cased <= b;
    endcase
endmodule
