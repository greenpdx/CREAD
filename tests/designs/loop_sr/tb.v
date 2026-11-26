// Set, hold, reset, hold. Set and reset are never released together,
// which would leave a real latch metastable and a simulator oscillating.
`timescale 1ns/1ps
module tb;
  reg s, r;
  wire q, qn;
  loop_sr dut (.s(s), .r(r), .q(q), .qn(qn));

  task show;
    $display("s=%b r=%b q=%b qn=%b", s, r, q, qn);
  endtask

  reg [1023:0] vcd_file;
  initial begin
    if ($value$plusargs("vcd=%s", vcd_file)) begin
      $dumpfile(vcd_file);
      $dumpvars(0, tb);
    end
    #10 show;                 // inputs unknown
    s = 0; r = 0; #10 show;   // never set: still unknown
    s = 1;        #10 show;
    s = 0;        #10 show;   // holds
    r = 1;        #10 show;
    r = 0;        #10 show;   // holds
    s = 1;        #10 show;
    r = 1;        #10 show;   // both: both outputs low
    r = 0;        #10 show;
    s = 1'bx;     #10 show;   // an unknown set while set: stays set
    s = 0; r = 1'bx; #10 show;
    $finish;
  end
endmodule
