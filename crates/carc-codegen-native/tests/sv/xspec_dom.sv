// A known operand that decides an `&&`, `||`, `&` or `|` makes the other operand's unknown bits irrelevant (LRM 11.4.7, 11.4.8, lane
// v9-dom): `valid[i] && (tab[i] == lookup)` with `tab[i]` never written is a known 0 while `valid[i]` is 0, and X once `valid[i]` is
// 1 (or the other way round for `||`). The generate loop reads the memory at constant positions; the scalars cover X on the
// non-deciding side, X on both sides and a known value that does not decide.
module tb;
  reg clk = 0;
  reg [7:0] cnt = 0;
  reg [3:0] valid = 0;
  reg [9:0] tab [0:3];
  reg [9:0] lookup = 0;
  reg [7:0] mask = 0;
  reg [7:0] xdata;          // X until cnt 40
  reg xe;                   // never written: X on both sides below
  reg en = 0;
  reg en2 = 1;
  wire [3:0] m_and, m_bit, m_or;
  for (genvar i = 0; i < 4; i++) begin : g
    assign m_and[i] = valid[i] && (tab[i] == lookup);
    assign m_bit[i] = valid[i] & (tab[i] == lookup);
    assign m_or[i] = !valid[i] || (tab[i] != lookup);
  end
  wire [7:0] b_and = mask & xdata;
  wire [7:0] b_or = ~mask | xdata;
  wire [7:0] b_mix = (mask & xdata) | 8'h0f;
  wire l_and = en && xdata[0];
  wire l_or = en2 || xdata[1];
  wire both = xe && xdata[0];
  wire both_or = xe || xdata[0];
  // a mux whose known select makes the unselected arm's unknown bits irrelevant (lane v9-xdom), an X select (LRM 11.4.11 merges the
  // arms bit by bit), and the replicated enable that masks an X operand (the Servant shape)
  wire [7:0] m_sel = en ? xdata : mask;
  wire [7:0] m_sel2 = en2 ? mask : xdata;
  wire [7:0] m_xsel = xe ? mask : xdata;
  wire [7:0] m_xsel2 = xe ? mask : mask;
  wire [7:0] m_rep = xdata & {8{en}};
  wire [7:0] m_rep2 = (xdata & {8{en}}) | (mask & {8{en2}});
  reg [7:0] q_ms, q_ms2, q_mx, q_mx2, q_mr, q_mr2;
  reg [3:0] q_and, q_bit, q_or;
  reg [7:0] q_ba, q_bo, q_bm;
  reg [3:0] q_l;
  always #5 clk = ~clk;
  always @(posedge clk) begin
    cnt <= cnt + 1;
    valid <= cnt[5:2] ^ cnt[3:0];
    lookup <= cnt[6:0] * 3;
    mask <= (cnt[3:2] == 0) ? 8'h00 : (cnt[3:2] == 1) ? 8'hff : cnt[7:0];
    en <= cnt[1];
    en2 <= cnt[2];
    if (cnt == 40) xdata <= 8'h5a;
    if (cnt >= 8 && cnt < 12) tab[cnt[1:0]] <= cnt * 5;
    q_and <= m_and;
    q_bit <= m_bit;
    q_or <= m_or;
    q_ba <= b_and;
    q_bo <= b_or;
    q_bm <= b_mix;
    q_l <= {l_and, l_or, both, both_or};
    q_ms <= m_sel;
    q_ms2 <= m_sel2;
    q_mx <= m_xsel;
    q_mx2 <= m_xsel2;
    q_mr <= m_rep;
    q_mr2 <= m_rep2;
  end
  initial begin
    repeat (64) begin
      #10 $display("t=%0t cnt=%0d v=%b and=%b bit=%b or=%b ba=%b bo=%b bm=%b l=%b ms=%b ms2=%b mx=%b mx2=%b mr=%b mr2=%b", $time, cnt, valid, q_and, q_bit, q_or, q_ba, q_bo, q_bm, q_l, q_ms, q_ms2, q_mx, q_mx2, q_mr, q_mr2);
    end
    $finish;
  end
endmodule
