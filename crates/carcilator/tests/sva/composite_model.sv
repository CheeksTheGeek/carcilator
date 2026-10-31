// Sequence operators against behavioural models. Each `cover sequence` counts every match of
// every attempt (IEEE 1800-2023 16.14.3), so the counter equals the number of (start, end) pairs.
module t;
  logic clk = 0;
  always #5 clk = ~clk;
  int cyc = 0;
  reg [63:0] crc = 64'h5aef0c8dd70a4497;
  wire a = crc[0], b = crc[3], c = crc[7], d = crc[12];
  int n_int = 0, n_and = 0, n_thr = 0, n_fm = 0, n_within = 0, n_rep = 0;
  int e_int = 0, e_and = 0, e_thr = 0, e_fm = 0, e_within = 0, e_rep = 0;

  cover sequence (@(posedge clk) (a ##1 b) intersect (c ##1 d)) n_int++;
  cover sequence (@(posedge clk) (a ##1 b) and (c ##2 d)) n_and++;
  cover sequence (@(posedge clk) a throughout (b ##1 c)) n_thr++;
  cover sequence (@(posedge clk) first_match(a ##[1:2] b)) n_fm++;
  cover sequence (@(posedge clk) a within (b ##2 c)) n_within++;
  cover sequence (@(posedge clk) a[*2:3]) n_rep++;

  // Model: history, index 0 = current tick (newest).
  bit [15:0] ha, hb, hc, hd;
  always @(posedge clk) begin
    ha = {ha[14:0], a};
    hb = {hb[14:0], b};
    hc = {hc[14:0], c};
    hd = {hd[14:0], d};
    if (cyc >= 1 && ha[1] && hb[0] && hc[1] && hd[0]) e_int++;
    // (a ##1 b) and (c ##2 d):
    // Both operands start together, so a joint match ends where the longer one does.
    if (cyc >= 2 && ha[2] && hb[1] && hc[2] && hd[0]) e_and++;
    if (cyc >= 1 && ha[1] && hb[1] && ha[0] && hc[0]) e_thr++;
    // first_match(a ##[1:2] b): per start s with a: b at s+1 (else b at s+2).
    if (cyc >= 1 && ha[1] && hb[0]) e_fm++;
    if (cyc >= 2 && ha[2] && !hb[1] && hb[0]) e_fm++;
    // a within (b ##2 c): match at t when b[t-2] && c[t] and a in t-2..t.
    if (cyc >= 2 && hb[2] && hc[0] && (ha[2] || ha[1] || ha[0])) e_within++;
    // a[*2:3]: every end of a run of length 2 or 3 (start and end pairs).
    if (cyc >= 1 && ha[1] && ha[0]) e_rep++;
    if (cyc >= 2 && ha[2] && ha[1] && ha[0]) e_rep++;
    crc <= {crc[62:0], crc[63] ^ crc[2] ^ crc[0]};
    cyc <= cyc + 1;
  end

  always @(negedge clk) begin
    if (cyc == 150) begin
      if (n_int != e_int || n_and != e_and || n_thr != e_thr || n_fm != e_fm ||
          n_within != e_within || n_rep != e_rep || n_int == 0 || n_and == 0 || n_thr == 0 ||
          n_fm == 0 || n_within == 0 || n_rep == 0)
        $display("FAIL int %0d/%0d and %0d/%0d thr %0d/%0d fm %0d/%0d within %0d/%0d rep %0d/%0d",
                 n_int, e_int, n_and, e_and, n_thr, e_thr, n_fm, e_fm, n_within, e_within,
                 n_rep, e_rep);
      else $display("PASS");
      $finish;
    end
  end
endmodule
