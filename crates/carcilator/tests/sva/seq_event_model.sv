// Sequence events (`@seq`): a waiter resumes once per tick at which the sequence has a match
// (IEEE 1800-2023 16.14.6), counted against a behavioural model. Two waiters on one sequence and a
// sequence that takes the default clocking see the same ticks.
module t;
  logic clk = 0;
  always #5 clk = ~clk;
  int cyc = 0;
  reg [63:0] crc = 64'h5aef0c8dd70a4497;
  wire a = crc[0], b = crc[5], c = crc[11];
  int n_rng = 0, n_rng2 = 0, n_cat = 0, n_dc = 0;
  int e_rng = 0, e_cat = 0;

  sequence s_rng;
    @(posedge clk) a ##[1:3] b;
  endsequence
  sequence s_cat;
    @(posedge clk) a ##1 b ##1 c;
  endsequence
  default clocking @(posedge clk);
  endclocking
  sequence s_dc;
    a ##1 b ##1 c;
  endsequence

  initial forever begin @s_rng; n_rng++; end
  initial forever begin @s_rng; n_rng2++; end
  initial forever begin @s_cat; n_cat++; end
  initial forever begin @s_dc; n_dc++; end

  bit [15:0] ha, hb, hc;
  always @(posedge clk) begin
    ha = {ha[14:0], a};
    hb = {hb[14:0], b};
    hc = {hc[14:0], c};
    if (hb[0] && (ha[1] || ha[2] || ha[3])) e_rng++;
    if (ha[2] && hb[1] && hc[0]) e_cat++;
    crc <= {crc[62:0], crc[63] ^ crc[2] ^ crc[0]};
    cyc <= cyc + 1;
  end

  always @(negedge clk) begin
    if (cyc == 300) begin
      if (n_rng != e_rng || n_rng2 != e_rng || n_cat != e_cat || n_dc != e_cat || e_rng == 0 ||
          e_cat == 0)
        $display("FAIL rng %0d/%0d/%0d cat %0d/%0d/%0d", n_rng, n_rng2, e_rng, n_cat, n_dc, e_cat);
      else $display("PASS");
      $finish;
    end
  end
endmodule
