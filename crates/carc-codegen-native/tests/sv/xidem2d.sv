// An `always_comb` that writes `f[i][j]` of a two-dimensional packed vector and reads it back in the same iteration reads
// nothing it did not write first (lane v9-heldwk). The footprint's `covered` bits saw the read `f[i][j]` as the whole row
// `f[i]` (a constant extract of an extract), the row was not yet written for j > 0, and the unit looked like one that reads
// what it writes: with the non-idempotent rule it left the static schedule (VeeR's store buffer, `GenLdFwd`).
module tb;
  localparam DEPTH = 4, BW = 4;
  logic [DEPTH-1:0] mh, ml, kill;
  logic [DEPTH-1:0][BW-1:0] fh, fl;
  logic [BW-1:0] ph, pl;
  logic [DEPTH-1:0] en;
  logic [7:0] addr [DEPTH-1:0];
  logic [7:0] cmp;
  reg clk = 0;
  always #5 clk = ~clk;
  always @(posedge clk) begin cmp <= cmp + 1; addr[cmp[1:0]] <= cmp; en <= en + 1; end
  initial begin cmp = 0; en = 0; for (int k = 0; k < DEPTH; k++) addr[k] = 0; kill = 0; end
  always_comb begin
    ph = '0; pl = '0;
    for (int i = 0; i < DEPTH; i++) begin
      mh[i] = (addr[i] == cmp) & en[i] & ~kill[i];
      ml[i] = (addr[i] == cmp + 8'd1) & en[i];
      for (int j = 0; j < BW; j++) begin
        fh[i][j] = mh[i] & en[j];
        ph[j] |= fh[i][j];
        fl[i][j] = ml[i] & en[j];
        pl[j] |= fl[i][j];
      end
    end
  end
  // the read comes before the write: this one does read what it writes
  logic [DEPTH-1:0][BW-1:0] g;
  logic [BW-1:0] pg;
  always_comb begin
    pg = '0;
    for (int j = 0; j < BW; j++) begin
      pg[j] |= g[1][j];
      g[1][j] = en[j];
    end
  end
  initial begin #100; $display("%b %b %b", ph, pl, pg); $finish; end
endmodule
