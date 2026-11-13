// Field-grain X guard (lane v9-xfield): a cluster that reads only known bits of a variable whose other bits stay X takes its fast body
// (LRM 6.8: an unwritten variable is X; 11.4: a result is X only where an operand bit it depends on is). Variables:
//   st  a packed struct whose `tag` is never written (X for the whole run) and whose `data` is written every cycle;
//   m   32 bits, bits 31:16 never written and never read; bit 5 of the written half turns X every seventh cycle (a read of m[7:0] must see it);
//   wv  96 bits (a limb array), bits 95:40 never written; readers of 39:8 (one limb) and 79:60 (two limbs, the second part X).
module tb;
  typedef struct packed {
    logic [7:0] tag;
    logic [7:0] data;
  } s_t;
  reg clk = 0;
  always #5 clk = ~clk;
  integer n = 0;
  s_t st;                 // tag never written
  s_t ost;                // a comb output whose tag is never written (a partly stored output)
  logic [31:0] m;         // 31:16 never written
  logic [95:0] wv;        // 95:40 never written
  logic [15:0] ra, rb, rc, rd;
  logic [31:0] rm;
  logic [31:0] rw1;
  logic [19:0] rw2;
  always_comb ost.data = st.data ^ 8'h3c;  // stores known bits into a variable whose other bits are X
  always_comb ra = st.data + 16'd1;        // known: reads data only
  always_comb rb = {8'h00, st.tag};        // X: reads the X field
  always_comb rc = {st.tag, st.data};      // X: reads both fields
  always_comb rm = {24'd0, m[7:0]} + 32'd3; // known except in the cycles m[5] is X
  always_comb rd = m[15:8] ^ 8'h5a;        // known
  always_comb rw1 = wv[39:8] + 32'd7;      // known: one limb
  always_comb rw2 = wv[79:60];             // X: the second limb's part is X
  always @(posedge clk) begin
    n <= n + 1;
    st.data <= n[7:0] * 8'd3;
    m[15:0] <= (n % 7 == 3) ? {n[9:0], 1'bx, 5'd0} : n[15:0] * 16'd5;
    wv[39:0] <= {n[7:0], n[7:0], n[7:0], n[7:0], n[7:0]};
  end
  integer k = 0;
  always @(negedge clk) begin
    $display("%0d ra=%h rb=%h rc=%h rd=%h rm=%h rw1=%h rw2=%h od=%h", n, ra, rb, rc, rd, rm, rw1, rw2, ost.data);
    k = k + 1;
    if (k == 40) $finish;
  end
endmodule
