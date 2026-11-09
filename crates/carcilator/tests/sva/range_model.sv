// Delay ranges and bounded repetition checked against a behavioural model of the attempts: an
// attempt is retained until a match clears it or its last endpoint expires, and fails when it
// expires (IEEE 1800-2023 16.9.2, 16.12; Verilator keeps it in a ring until then).
module t;
  logic clk = 0;
  always #5 clk = ~clk;
  int cyc = 0;
  reg [63:0] crc = 64'h5aef0c8dd70a4497;
  wire a = crc[0], b = crc[5], c = crc[11];
  int f_rng = 0, f_rngseq = 0, f_rep = 0;
  int e_rng = 0, e_rngseq = 0, e_rep = 0;

  assert property (@(posedge clk) disable iff (cyc < 2) a |-> ##[1:3] b) else f_rng++;
  assert property (@(posedge clk) disable iff (cyc < 2) a |-> ##[1:3] (b ##1 c)) else f_rngseq++;
  assert property (@(posedge clk) disable iff (cyc < 2) a |-> b[*2]) else f_rep++;

  // Model: history of the sampled signals, newest first.
  bit [15:0] ha, hb, hc;
  always @(posedge clk) begin
    ha = {ha[14:0], a};
    hb = {hb[14:0], b};
    hc = {hc[14:0], c};
    if (cyc >= 2) begin
      // ##[1:3] b: the attempt that started 3 ticks ago fails when b was false at 1,2,3.
      if (ha[3] && !hb[2] && !hb[1] && !hb[0] && cyc >= 5) e_rng++;
      // ##[1:3] (b ##1 c): endpoints at start+2..start+4 (b at 1..3 then c); expires at +4.
      if (ha[4] && cyc >= 6 && !((hb[3] && hc[2]) || (hb[2] && hc[1]) || (hb[1] && hc[0])))
        e_rngseq++;
      // b[*2]: fails at the first b that is false: tick 0 or 1. Each attempt is reported on its
      // own (16.14.1), so the attempts of age 0 and 1 can both fail at one tick.
      if (ha[0] && !hb[0]) e_rep++;
      if (ha[1] && hb[1] && !hb[0]) e_rep++;
    end
    crc <= {crc[62:0], crc[63] ^ crc[2] ^ crc[0]};
    cyc <= cyc + 1;
  end

  always @(negedge clk) begin
    if (cyc == 200) begin
      if (f_rng != e_rng || f_rngseq != e_rngseq || f_rep != e_rep || f_rng == 0 || f_rep == 0)
        $display("FAIL rng %0d/%0d seq %0d/%0d rep %0d/%0d", f_rng, e_rng, f_rngseq, e_rngseq,
                 f_rep, e_rep);
      else $display("PASS");
      $finish;
    end
  end
endmodule
