// lane v9-calperf: a 12 818-bit four-state bus and a packed struct of the same width (Caliptra's assertion processes), written by
// clocked logic and read by selects in a process that suspends (an `always @(negedge clk)` with an assertion): a select of a member
// (12 288 bits at bit 2) at a variable offset (`st.data[sel*2+1]`), variable-offset selects of the bus, selects past the member (X) and
// past the bus (X), a whole-bus copy (not only selected from), with X and Z in both. The selects read the planes in place
// (`qsel_wide_pl`); nothing builds a `BitVec` of the whole variable.
module top;
  typedef struct packed { logic [527:0] pad; logic [23:0][511:0] data; logic [1:0] tail; } st_t;   // 12 818 bits: `data` is at bit 2
  logic clk = 0;
  logic [12817:0] bus;
  st_t st;
  logic [511:0] r1, r2, r3, r4, r5;
  logic [12817:0] whole;
  logic [7:0] sm;
  logic [2:0] sel;
  integer i, n = 0;
  always #5 clk = ~clk;
  initial begin
    for (i = 0; i < 12818; i += 32) bus[i +: 32] = 32'h9e3779b9 * (i + 1);
    for (i = 0; i < 24; i++) st.data[i] = {16{32'h01020304 + i}};
    st.pad = 'h5a; st.tail = 2'b1x;
    st.data[4][100] = 1'bx;
    st.data[22][7] = 1'bz;
    bus[5000] = 1'bx;
    bus[12300] = 1'bz;
    bus[12700 +: 3] = 3'bx1z;
    sel = 0;
  end
  always_ff @(posedge clk) begin
    bus <= {bus[12816:0], bus[12817] ^ bus[1]};
    st <= {st[12816:0], st[12817] ^ st[5] ^ (n == 6)};
    n <= n + 1;
  end
  always @(negedge clk) begin
    r1 = st.data[sel * 2 + 1];             // the member (12 288 bits at bit 2), then 512 at a variable offset
    r2 = bus[sel * 1500 + 3 +: 512];
    sm = bus[12817 -: 8];
    r3 = st.data[sel * 4];                 // index 28 (sel = 7) is past the member: X
    r4 = bus[sel * 2500 + 9000 +: 512];    // partly or wholly past the bus: X
    r5 = {st.data[sel][500 +: 8], st.data[5][3 +: 60], st.tail, bus[64 +: 8]};
    whole = bus;
    $display("%0d %h %h %h %h %h %h", sel, r1, r2, sm, r3, r4, r5);
    $display("%h", whole[12700 +: 64]);
    assert (n >= 0) else $error("negative");
    sel = sel + 3'd1;
    if (n == 10) $finish;
  end
  // concurrent assertions (Caliptra's `caliptra_top_sva.sv`: threads on the event kernel): the antecedent and the whole
  // consequent are evaluated at every edge, a member of the struct at a variable index, then 32 bits of it
  logic ok = 1, ant = 0;
  logic [31:0] other [0:3];
  initial begin other[0] = 32'h01020304; other[1] = 32'h0; other[2] = 32'hx; other[3] = 32'h11223344; end
  always_ff @(posedge clk) ant <= (n % 3 != 0);
  for (genvar d = 0; d < 4; d++) begin : g
    a: assert property (@(posedge clk) disable iff (!ok) ant |-> st.data[sel][d * 32 +: 32] == other[d])
      else $display("A%0d %0d %h %h", d, n, st.data[sel][d * 32 +: 32], bus[d * 700 + 5 +: 40]);
  end
endmodule
