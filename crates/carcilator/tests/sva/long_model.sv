// Long delays and repetition counts (the vector-state paths: delay rings for threads of a known
// age, level matrices behind `throughout`, a count register for a boolean run in an unbounded
// sequence) checked against a behavioural model of the attempts. Delay and count lengths are
// small here; the code emitted does not depend on them.
module t;
  logic clk = 0;
  always #5 clk = ~clk;
  int cyc = 0;
  reg [63:0] crc = 64'h5aef0c8dd70a4497;
  wire a = crc[0], b = crc[7] & crc[13] & crc[22], c = crc[1] | crc[9] | crc[20], d = crc[5] | crc[12];
  int f_rng = 0, n_pair = 0, n_fm = 0, n_thr = 0, n_thr_eq = 0, n_run = 0, n_run_b = 0;
  int e_rng = 0, e_pair = 0, e_fm = 0, e_thr = 0, e_thr_eq = 0, e_run = 0, e_run_b = 0;

  assert property (@(posedge clk) disable iff (cyc < 2) a |-> ##[2:6] b) else f_rng++;
  cover sequence (@(posedge clk) a ##[3:7] b) n_pair++;
  cover sequence (@(posedge clk) first_match(a ##[3:7] b)) n_fm++;
  cover sequence (@(posedge clk) c throughout (a ##[3:6] b)) n_thr++;
  cover sequence (@(posedge clk) c throughout (a ##5 b)) n_thr_eq++;
  cover sequence (@(posedge clk) a ##1 d[*4:$]) n_run++;
  cover sequence (@(posedge clk) a ##1 d[*3]) n_run_b++;

  // Model: history, index 0 = current tick (newest).
  bit [39:0] ha, hb, hc, hd;
  always @(posedge clk) begin
    ha = {ha[38:0], a};
    hb = {hb[38:0], b};
    hc = {hc[38:0], c};
    hd = {hd[38:0], d};
    if (cyc >= 8 && ha[6] && !(|hb[4:0])) e_rng++;
    begin
      // a |-> ##[2:6] b fails when the attempt of 6 ticks ago saw no b at 2..6.
      for (int k = 3; k <= 7; k++) begin
        automatic bit earlier = 0;
        automatic bit all_c = 1;
        for (int e = 3; e < k; e++) earlier |= hb[k-e];
        if (ha[k] && hb[0]) e_pair++;
        if (ha[k] && hb[0] && !earlier) e_fm++;
        for (int e = 0; e <= k; e++) all_c &= hc[e];
        if (k <= 6 && ha[k] && hb[0] && all_c) e_thr++;
      end
      begin
        automatic bit all_c = 1;
        for (int e = 0; e <= 5; e++) all_c &= hc[e];
        if (ha[5] && hb[0] && all_c) e_thr_eq++;
      end
      // a ##1 d[*4:$]: some run of d ending now, at least 4 long, preceded by a.
      begin
        automatic bit hit = 0;
        automatic bit run = 1;
        for (int j = 1; j < 30; j++) begin
          run &= hd[j-1];
          if (run && j >= 4 && ha[j]) hit = 1;
        end
        if (hit) e_run++;
      end
      if (ha[3] && hd[2] && hd[1] && hd[0]) e_run_b++;
    end
    crc <= {crc[62:0], crc[63] ^ crc[2] ^ crc[0]};
    cyc <= cyc + 1;
  end

  always @(negedge clk) begin
    if (cyc == 600) begin
      if (f_rng != e_rng || n_pair != e_pair || n_fm != e_fm || n_thr != e_thr ||
          n_thr_eq != e_thr_eq || n_run != e_run || n_run_b != e_run_b || f_rng == 0 ||
          n_pair == 0 || n_fm == 0 || n_thr == 0 || n_thr_eq == 0 || n_run == 0 || n_run_b == 0)
        $display("FAIL rng %0d/%0d pair %0d/%0d fm %0d/%0d thr %0d/%0d eq %0d/%0d run %0d/%0d runb %0d/%0d",
                 f_rng, e_rng, n_pair, e_pair, n_fm, e_fm, n_thr, e_thr, n_thr_eq, e_thr_eq,
                 n_run, e_run, n_run_b, e_run_b);
      else $display("PASS");
      $finish;
    end
  end
endmodule
