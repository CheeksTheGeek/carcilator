`include "chk.svh"
module wide_chk #(parameter int W = 130, parameter string TAG = "x") ();
  logic [63:0] st = 64'h9E3779B97F4A7C15;
  function automatic logic [63:0] nxt();
    st ^= st << 13; st ^= st >> 7; st ^= st << 17; return st;
  endfunction
  function automatic logic [W-1:0] rnd();
    logic [W-1:0] v; v = '0;
    for (int i = 0; i < W; i += 64) begin v = (v << 64) ^ W'(nxt()); end
    // sometimes force special shapes
    case (nxt() % 8)
      0: v = '0;
      1: v = '1;
      2: v = W'(1) << (nxt() % W);
      3: v = ~(W'(1) << (nxt() % W));
      default: ;
    endcase
    return v;
  endfunction
  logic [W-1:0] a, b, c, q, r, ref_u, t1, t2;
  logic signed [W-1:0] sa, sb, sq, sr, ref_s;
  logic signed [W:0] ea, eb, ed;
  logic [W:0] ua1, ub1, ud1;
  int bad_add, bad_mul, bad_div, bad_sdiv, bad_shl, bad_shr, bad_ashr, bad_cmp, bad_scmp, bad_pow, bad_misc, bad_x, bad_red, bad_sel;
  int k, n;
  logic lt;
  initial begin
    bad_add = 0; bad_mul = 0; bad_div = 0; bad_sdiv = 0; bad_shl = 0; bad_shr = 0; bad_ashr = 0; bad_cmp = 0; bad_scmp = 0;
    bad_pow = 0; bad_misc = 0; bad_x = 0; bad_red = 0; bad_sel = 0;
    for (n = 0; n < 120; n++) begin
      a = rnd(); b = rnd(); c = rnd(); sa = a; sb = b;
      // add / sub
      if (((a + b) - b) !== a) bad_add++;
      if (((a - b) + b) !== a) bad_add++;
      if ((a - b) !== (a + (~b + 1'b1))) bad_add++;
      if ((-a) !== (~a + 1'b1)) bad_add++;
      // mul
      if ((a * (b + c)) !== (a * b + a * c)) bad_mul++;
      if ((a * b) !== (b * a)) bad_mul++;
      // div / mod unsigned
      if (b != 0) begin
        q = a / b; r = a % b;
        if ((q * b + r) !== a) bad_div++;
        if (!(r < b)) bad_div++;
      end
      // signed div / mod
      if (sb != 0) begin
        sq = sa / sb; sr = sa % sb;
        if ((sq * sb + sr) !== sa) bad_sdiv++;
        // |r| < |b|
        t1 = sr[W-1] ? -sr : sr; t2 = sb[W-1] ? -sb : sb;
        if (!(t1 < t2) && !(sb[W-1] && t2 == sb)) bad_sdiv++;
        if (sr != 0 && sr[W-1] !== sa[W-1]) bad_sdiv++;
      end
      // shifts
      k = int'(nxt() % (W + 4));
      if (n < 8) k = n * (W / 8);
      ref_u = a; for (int j = 0; j < k; j++) ref_u = ref_u + ref_u;
      if ((a << k) !== ref_u) bad_shl++;
      if ((a <<< k) !== ref_u) bad_shl++;
      if (k < W) begin
        t1 = 1; for (int j = 0; j < k; j++) t1 = t1 + t1;
        if ((a >> k) !== (a / t1)) bad_shr++;
      end else begin
        if ((a >> k) !== '0) bad_shr++;
      end
      sr = sa >>> k;
      ref_s = sa[W-1] ? ~((~a) >> k) : (a >> k);
      if (sr !== ref_s) bad_ashr++;
      if ((a >>> k) !== (a >> k)) bad_ashr++;
      // unsigned compare via W+1 subtraction
      ua1 = {1'b0, a}; ub1 = {1'b0, b}; ud1 = ua1 - ub1; lt = ud1[W];
      if ((a < b) !== lt) bad_cmp++;
      if ((a >= b) !== !lt) bad_cmp++;
      if ((a > b) !== ((b < a))) bad_cmp++;
      if ((a <= b) !== (!(b < a))) bad_cmp++;
      if ((a == b) !== ((a ~^ b) === '1)) bad_cmp++;
      if ((a != b) !== !(a == b)) bad_cmp++;
      // signed compare
      ea = sa; eb = sb; ed = ea - eb; lt = ed[W];
      if ((sa < sb) !== lt) bad_scmp++;
      if ((sa >= sb) !== !lt) bad_scmp++;
      if ((sa > sb) !== (sb < sa)) bad_scmp++;
      // power
      if ((a ** 3) !== (a * a * a)) bad_pow++;
      if ((a ** 0) !== W'(1)) bad_pow++;
      if ((a ** 1) !== a) bad_pow++;
      if ((sa ** 4) !== (sa * sa * sa * sa)) bad_pow++;
      // reductions
      if ((&a) !== (a == '1)) bad_red++;
      if ((|a) !== (a != 0)) bad_red++;
      if ((^a) !== ($countones(a) % 2 == 1)) bad_red++;
      if ((~&a) !== !(&a)) bad_red++;
      if ((~^a) !== !(^a)) bad_red++;
      // selects / concat
      k = int'(nxt() % (W - 1)) + 1;
      if ((((a >> k) << k) | ((a << (W - k)) >> (W - k))) !== a) bad_sel++;
            t1 = a >> k;
      if (a[k +: 1] !== t1[0]) bad_sel++;
      if (({2{a}} >> W) !== {{W{1'b0}}, a}[W-1:0]) bad_sel++;
      // x propagation
      k = int'(nxt() % W); t1 = a; t1[k] = 1'bx;
      if ((t1 + b) !== {W{1'bx}}) bad_x++;
      if ((t1 - b) !== {W{1'bx}}) bad_x++;
      if ((t1 * b) !== {W{1'bx}}) bad_x++;
      if ((b + t1) !== {W{1'bx}}) bad_x++;
      if ((t1 / (b | 1)) !== {W{1'bx}}) bad_x++;
      if ((a % t1) !== {W{1'bx}}) bad_x++;
      if ((t1 < b) !== 1'bx) bad_x++;
      if ((t1 >= b) !== 1'bx) bad_x++;
      if ((t1 << 3) !== (({t1[W-1:0]} << 3))) bad_x++;
      t2 = a; t2[k] = 1'b1; if ((&t1) !== (t2 == '1 ? 1'bx : 1'b0)) bad_x++;
      t2 = a; t2[k] = 1'b0; if ((|t1) !== (t2 == 0 ? 1'bx : 1'b1)) bad_x++;
      if ((^t1) !== 1'bx) bad_x++;
      if ((a == t1) !== 1'bx && (a == t1) !== 1'b0) bad_x++;
      if ((a === t1) !== 1'b0) bad_x++;
      if ((a !== t1) !== 1'b1) bad_x++;
      if ((a >> t1[3:0]) !== {W{1'bx}} && $isunknown(t1[3:0])) bad_x++;
    end
    $display("%s 11.4.3-wide-ops/%s/add", bad_add == 0 ? "PASS" : "FAIL", TAG);
    $display("%s 11.4.3-wide-ops/%s/mul", bad_mul == 0 ? "PASS" : "FAIL", TAG);
    $display("%s 11.4.3-wide-ops/%s/div", bad_div == 0 ? "PASS" : "FAIL", TAG);
    $display("%s 11.4.3-wide-ops/%s/sdiv", bad_sdiv == 0 ? "PASS" : "FAIL", TAG);
    $display("%s 11.4.3-wide-ops/%s/shl", bad_shl == 0 ? "PASS" : "FAIL", TAG);
    $display("%s 11.4.3-wide-ops/%s/shr", bad_shr == 0 ? "PASS" : "FAIL", TAG);
    $display("%s 11.4.3-wide-ops/%s/ashr", bad_ashr == 0 ? "PASS" : "FAIL", TAG);
    $display("%s 11.4.3-wide-ops/%s/cmp", bad_cmp == 0 ? "PASS" : "FAIL", TAG);
    $display("%s 11.4.3-wide-ops/%s/scmp", bad_scmp == 0 ? "PASS" : "FAIL", TAG);
    $display("%s 11.4.3-wide-ops/%s/pow", bad_pow == 0 ? "PASS" : "FAIL", TAG);
    $display("%s 11.4.3-wide-ops/%s/red", bad_red == 0 ? "PASS" : "FAIL", TAG);
    $display("%s 11.4.3-wide-ops/%s/sel", bad_sel == 0 ? "PASS" : "FAIL", TAG);
    $display("%s 11.4.3-wide-ops/%s/x", bad_x == 0 ? "PASS" : "FAIL", TAG);
  end
endmodule
//@rule 11.4.3-wide-ops
module r_11_4_3_wide_ops;
  // Multi-word (33..200 bit) operators checked against algebraic identities and against the
  // shift/compare/reduction definitions: no simulator output is used as an oracle.
  wide_chk #(33, "w33") u33();
  wide_chk #(64, "w64") u64();
  wide_chk #(65, "w65") u65();
  wide_chk #(100, "w100") u100();
  wide_chk #(130, "w130") u130();
  wide_chk #(200, "w200") u200();
endmodule
