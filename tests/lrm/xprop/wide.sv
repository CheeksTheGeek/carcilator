// The X rules of ops.sv at the widths where the representation changes (64-bit word, 128-bit plane pair, multi-limb).
// The unknown bit sits in the top limb and the deciding known bit in the bottom one, and the other way round.
module wprobe #(parameter int W = 8);
  typedef logic [W-1:0] v_t;
  v_t a, b, ax_hi, ax_lo, ones, zeros;
  logic r1;
  v_t r;
  task automatic chk(input string id, input logic ok);
    if (ok === 1'b1) $display("PASS %s-%0d", id, W); else $display("FAIL %s-%0d", id, W);
  endtask
  initial begin
    ones = '1; zeros = '0;
    ax_hi = '0; ax_hi[W-1] = 1'bx;               // x only in the top bit, zeros elsewhere
    ax_lo = '1; ax_lo[0] = 1'bx;                 // x only in the bottom bit, ones elsewhere
    a = '0; a[W-1] = 1'b1;                       // known, differs from ax_hi's x position
    #1;
    r = zeros & ax_hi;                chk("and-0-dominates", r === zeros);
    r = ones | ax_hi;                 chk("or-1-dominates", r === ones);
    r = ones & ax_hi;                 chk("and-1-passes-x", r === ax_hi);
    r = ones ^ ax_hi;                 chk("xor-x-position", r[W-1] === 1'bx && r[W-2:0] === ~'0);
    r1 = &ax_hi;                      chk("redand-0-wins", r1 === 1'b0);
    r1 = |ax_lo;                      chk("redor-1-wins", r1 === 1'b1);
    r1 = &ax_lo;                      chk("redand-x", r1 === 1'bx);
    r1 = ^ax_hi;                      chk("redxor-x", r1 === 1'bx);
    r1 = (ax_hi == ones);             chk("eq-known-mismatch", r1 === 1'b0);           // bit 0 differs, x is at the top
    r1 = (ax_lo == zeros);            chk("eq-known-mismatch-lo", r1 === 1'b0);        // bit 1 differs (W>1)
    r1 = (ax_hi == zeros);            chk("eq-ambiguous", r1 === 1'bx);
    r1 = (ax_hi != zeros);            chk("ne-ambiguous", r1 === 1'bx);
    r1 = (ax_hi === ax_hi);           chk("caseeq", r1 === 1'b1);
    r1 = (ax_hi ==? ones);            chk("weq-mismatch-low-before-x", r1 === 1'b0);   // known mismatch at bit 0, lhs x at top
    r1 = (ax_lo ==? zeros);           chk("weq-mismatch-high-after-x", r1 === 1'b0);   // lhs x at bit 0, known mismatch above it
    r1 = (ax_hi ==? zeros);           chk("weq-ambiguous", r1 === 1'bx);
    r1 = (ones ==? ax_hi);            chk("weq-rhs-wildcard", r1 === 1'b0);            // bit 0 of ones is 1, rhs bit 0 is 0
    r1 = (a ==? ax_hi);               chk("weq-rhs-wildcard-top", r1 === 1'b1);
    r1 = (ax_lo inside {zeros});      chk("inside-mismatch-after-x", r1 === 1'b0);
    r1 = (ax_hi inside {zeros});      chk("inside-ambiguous", r1 === 1'bx);
    r1 = (ax_hi < ones);              chk("lt-x", r1 === 1'bx);
    r = ax_hi + 1;                    chk("add-x-all", r === {W{1'bx}});
    r = ax_hi >> 1;                   chk("shr-x-data", r[W-2] === 1'bx && r[W-1] === 1'b0);
    r = ones << ax_hi[W-1:0];         chk("shl-x-count", r === {W{1'bx}});
    r = (ax_hi[W-1] ? ones : zeros);  chk("cond-x-merge", r === {W{1'bx}});
    r = (ax_hi[W-1] ? ones : ones);   chk("cond-x-same", r === ones);
    r = (|ax_lo ? zeros : ones);      chk("cond-known", r === zeros);
    r1 = 1'b0; if (ax_hi) r1 = 1'b1;  chk("if-x-false", r1 === 1'b0);
    r1 = 1'b0; if (ax_lo) r1 = 1'b1;  chk("if-has-1-true", r1 === 1'b1);
    r1 = 1'b0; if (ax_hi[W-1]) r1 = 1'b1; chk("if-x-bit-false", r1 === 1'b0);
    r = 'x; r[0] = 1'b1;              chk("part-write", r[W-1:1] === {(W-1){1'bx}} && r[0] === 1'b1);
    r = ax_hi; r = ~r;                chk("not-x", r[W-1] === 1'bx && r[W-2:0] === ~'0);
    case (ax_hi) zeros: r1 = 1'b1; default: r1 = 1'b0; endcase
                                      chk("case-x-default", r1 === 1'b0);
    casex (ax_hi) zeros: r1 = 1'b1; default: r1 = 1'b0; endcase
                                      chk("casex-x-wild", r1 === 1'b1);
    r1 = $isunknown(ax_lo);           chk("isunknown", r1 === 1'b1);
    r1 = $isunknown(ones);            chk("isunknown-known", r1 === 1'b0);
  end
endmodule

module xprop_wide;
  wprobe #(2)   w2();
  wprobe #(8)   w8();
  wprobe #(63)  w63();
  wprobe #(64)  w64();
  wprobe #(65)  w65();
  wprobe #(127) w127();
  wprobe #(128) w128();
  wprobe #(129) w129();
  wprobe #(200) w200();
  initial #5 $finish;
endmodule
