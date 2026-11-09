// LRM X propagation through operators (11.4, 11.4.11, 12.4, 12.5). Every rule prints one PASS/FAIL line.
// Operands are variables so nothing is folded; the expected values come from the LRM tables, not from a simulator.
module xprop_ops;
  logic       x1, z1, o1, l1;                 // 1'bx, 1'bz, 1'b1, 1'b0
  logic [3:0] vx, v1x0, v0x0, v1010, v0101, vz;
  logic [3:0] r4;
  logic       r1;
  integer     k, kx;
  task automatic chk(input string id, input logic ok);
    if (ok === 1'b1) $display("PASS %s", id); else $display("FAIL %s", id);
  endtask
  initial begin
    x1 = 1'bx; z1 = 1'bz; o1 = 1'b1; l1 = 1'b0;
    vx = 4'bxxxx; vz = 4'bzzzz; v1x0 = 4'b1x00; v0x0 = 4'b0x00; v1010 = 4'b1010; v0101 = 4'b0101;
    k = 3; kx = 'x;
    #1;
    // 11.4.8 bitwise operators (tables 11-5 .. 11-8)
    r4 = v1010 & vx;      chk("and-0-dominates",   r4 === 4'bx0x0);
    r4 = v1010 | vx;      chk("or-1-dominates",    r4 === 4'b1x1x);
    r4 = v1010 ^ vx;      chk("xor-x",             r4 === 4'bxxxx);
    r4 = ~vx;             chk("not-x",             r4 === 4'bxxxx);
    r4 = v1010 & vz;      chk("and-z-is-x",        r4 === 4'bx0x0);
    r4 = v1010 ~^ vx;     chk("xnor-x",            r4 === 4'bxxxx);
    r4 = v1010 & v1x0;    chk("and-mixed",         r4 === 4'b1000);
    // 11.4.7 logical operators: 0 && x = 0, 1 || x = 1, otherwise x
    r1 = l1 && x1;        chk("land-0-dominates",  r1 === 1'b0);
    r1 = x1 && l1;        chk("land-0-dominates-rhs", r1 === 1'b0);
    r1 = o1 && x1;        chk("land-1-x",          r1 === 1'bx);
    r1 = o1 || x1;        chk("lor-1-dominates",   r1 === 1'b1);
    r1 = x1 || o1;        chk("lor-1-dominates-rhs", r1 === 1'b1);
    r1 = l1 || x1;        chk("lor-0-x",           r1 === 1'bx);
    r1 = !x1;             chk("lnot-x",            r1 === 1'bx);
    r1 = l1 -> x1;        chk("impl-false-antecedent", r1 === 1'b1);
    r1 = x1 -> o1;        chk("impl-true-consequent",  r1 === 1'b1);
    r1 = o1 -> x1;        chk("impl-x",            r1 === 1'bx);
    r1 = x1 <-> x1;       chk("equiv-x",           r1 === 1'bx);
    r1 = v1x0 && l1;      chk("land-vec-0",        r1 === 1'b0);
    r1 = v1x0 || l1;      chk("lor-vec-has-1",     r1 === 1'b1);
    r1 = v0x0 || l1;      chk("lor-vec-only-x",    r1 === 1'bx);
    // 11.4.9 reduction operators
    r1 = &v0x0;           chk("red-and-0",         r1 === 1'b0);
    r1 = &v1x0;           chk("red-and-has-0",     r1 === 1'b0);
    r1 = &4'b1x11;        chk("red-and-x",         r1 === 1'bx);
    r1 = |v1x0;           chk("red-or-1",          r1 === 1'b1);
    r1 = |v0x0;           chk("red-or-x",          r1 === 1'bx);
    r1 = ^v1x0;           chk("red-xor-x",         r1 === 1'bx);
    r1 = ~&v0x0;          chk("red-nand-0",        r1 === 1'b1);
    r1 = ~|v1x0;          chk("red-nor-1",         r1 === 1'b0);
    r1 = &vz;             chk("red-and-z",         r1 === 1'bx);
    // 11.4.5 equality: ambiguous only if no known bit pair differs
    r1 = v1x0 == v0x0;    chk("eq-known-bit-differs", r1 === 1'b0);
    r1 = v1x0 != v0x0;    chk("ne-known-bit-differs", r1 === 1'b1);
    r1 = v0x0 == v0x0;    chk("eq-ambiguous",      r1 === 1'bx);
    r1 = v0x0 != v0x0;    chk("ne-ambiguous",      r1 === 1'bx);
    r1 = v0x0 === v0x0;   chk("caseeq-x",          r1 === 1'b1);
    r1 = v0x0 !== v1x0;   chk("casene",            r1 === 1'b1);
    r1 = vx == vx;        chk("eq-allx",           r1 === 1'bx);
    // 11.4.6 wildcard equality: x/z in the right operand is a wildcard, in the left it is ambiguous
    r1 = v1010 ==? 4'b1x1x; chk("weq-rhs-wildcard", r1 === 1'b1);
    r1 = v1010 ==? 4'b0x1x; chk("weq-mismatch",     r1 === 1'b0);
    r1 = v1x0 ==? 4'b1000; chk("weq-lhs-x-ambiguous", r1 === 1'bx);
    r1 = v1x0 ==? 4'b0010; chk("weq-lhs-x-mismatch",  r1 === 1'b0);
    r1 = v1x0 !=? 4'b1000; chk("wne-lhs-x-ambiguous", r1 === 1'bx);
    // relational and arithmetic: any x bit gives x
    r1 = v1x0 < v1010;    chk("lt-x",              r1 === 1'bx);
    r1 = v1010 >= vx;     chk("ge-x",              r1 === 1'bx);
    r4 = v1010 + v0x0;    chk("add-x-all",         r4 === 4'bxxxx);
    r4 = v1010 - vx;      chk("sub-x-all",         r4 === 4'bxxxx);
    r4 = v1010 * v0x0;    chk("mul-x-all",         r4 === 4'bxxxx);
    r4 = v1010 / 4'd0;    chk("div-zero-x",        r4 === 4'bxxxx);
    r4 = v1010 % 4'd0;    chk("mod-zero-x",        r4 === 4'bxxxx);
    r4 = 4'd0 * vx;       chk("mul-zero-times-x",  r4 === 4'bxxxx);
    r4 = -v0x0;           chk("neg-x",             r4 === 4'bxxxx);
    kx = 'x; k = k + kx;  chk("int-add-x",         ^k === 1'bx);
    k = 2;
    // shifts: unknown shift count gives all x; unknown data shifts as data
    r4 = v1010 << kx;     chk("shl-x-count",       r4 === 4'bxxxx);
    r4 = v1010 >> kx;     chk("shr-x-count",       r4 === 4'bxxxx);
    r4 = v1x0 << 1;       chk("shl-x-data",        r4 === 4'bx000);
    r4 = v1x0 >> 1;       chk("shr-x-data",        r4 === 4'b01x0);
    r4 = v1x0 >>> 1;      chk("ashr-unsigned",     r4 === 4'b01x0);
    // 11.4.11 conditional operator: x condition merges bitwise, equal bits survive
    r4 = x1 ? v1010 : v1010; chk("cond-x-same",    r4 === 4'b1010);
    r4 = x1 ? v1010 : v1x0;  chk("cond-x-merge",   r4 === 4'b1xx0);
    r4 = x1 ? v1010 : v0101; chk("cond-x-all-differ", r4 === 4'bxxxx);
    r4 = z1 ? v1010 : v1010; chk("cond-z-same",    r4 === 4'b1010);
    r4 = v0x0 ? v1010 : v0101; chk("cond-vec-x-cond", r4 === 4'bxxxx);
    r4 = v1x0 ? v1010 : v0101; chk("cond-vec-has-1", r4 === 4'b1010);
    r4 = o1 ? v1010 : vx;    chk("cond-true-ignores-x", r4 === 4'b1010);
    // 11.4.12 concatenation / replication keep x
    r4 = {x1, 1'b1, l1, z1}; chk("concat-x-z",     r4 === 4'bx10z);
    // 11.5.1 select with an unknown index: read gives x, write is ignored
    r1 = v1010[kx];       chk("bitsel-x-index",    r1 === 1'bx);
    r1 = v1010[7];        chk("bitsel-oob",        r1 === 1'bx);
    r4 = 4'b0000; r4[kx] = 1'b1; chk("bitsel-x-write-ignored", r4 === 4'b0000);
    r1 = 1'b0; r4 = v1010; r4 = {2'b00, v1010[kx +: 2]}; chk("partsel-x-index", r4 === 4'b00xx);
    // 11.4.13 inside: uses ==?, so an x in the item is a wildcard; an ambiguous match gives x
    r1 = (v1010 inside {4'b1x1x});   chk("inside-wildcard", r1 === 1'b1);
    r1 = (v1x0 inside {4'b1000});    chk("inside-x-lhs",    r1 === 1'bx);
    r1 = (v1x0 inside {4'b0000});    chk("inside-mismatch", r1 === 1'b0);
    // 12.4 if: an unknown condition is false
    r1 = 1'b0; if (x1) r1 = 1'b1; else r1 = 1'b0;    chk("if-x-else", r1 === 1'b0);
    r1 = 1'b0; if (!x1) r1 = 1'b1; else r1 = 1'b0;   chk("if-notx-else", r1 === 1'b0);
    r1 = 1'b0; if (v0x0) r1 = 1'b1; else r1 = 1'b0;  chk("if-vec-x-else", r1 === 1'b0);
    r1 = 1'b0; if (v1x0) r1 = 1'b1; else r1 = 1'b0;  chk("if-vec-has-1-true", r1 === 1'b1);
    r1 = 1'b0; if (l1 && x1) r1 = 1'b1; else r1 = 1'b0; chk("if-and-dominated", r1 === 1'b0);
    r1 = 1'b0; if (o1 || x1) r1 = 1'b1; else r1 = 1'b0; chk("if-or-dominated", r1 === 1'b1);
    // 12.5 case: === match, x selector matches only an x item, never skips to a later known item
    r4 = 4'd0; case (vx) 4'b0000: r4 = 4'd1; 4'bxxxx: r4 = 4'd2; default: r4 = 4'd3; endcase
    chk("case-x-matches-x-item", r4 === 4'd2);
    r4 = 4'd0; case (vx) 4'b0000: r4 = 4'd1; 4'b1111: r4 = 4'd2; default: r4 = 4'd3; endcase
    chk("case-x-takes-default", r4 === 4'd3);
    r4 = 4'd0; case (vx) 4'b0000: r4 = 4'd1; endcase
    chk("case-x-no-match-no-default", r4 === 4'd0);
    r4 = 4'd0; casez (v1x0) 4'b1000: r4 = 4'd1; default: r4 = 4'd3; endcase
    chk("casez-x-is-not-wildcard", r4 === 4'd3);
    r4 = 4'd0; casez (v1x0) 4'b1?00: r4 = 4'd1; default: r4 = 4'd3; endcase
    chk("casez-item-qmark-matches-x", r4 === 4'd1);
    r4 = 4'd0; casez (vz) 4'b1111: r4 = 4'd1; 4'b????: r4 = 4'd2; default: r4 = 4'd3; endcase
    chk("casez-z-is-wildcard", r4 === 4'd1);
    r4 = 4'd0; casex (v1x0) 4'b1000: r4 = 4'd1; default: r4 = 4'd3; endcase
    chk("casex-x-is-wildcard", r4 === 4'd1);
    r4 = 4'd0; casex (v1010) 4'b1x1x: r4 = 4'd1; default: r4 = 4'd3; endcase
    chk("casex-item-x-wildcard", r4 === 4'd1);
    r4 = 4'd0; case (1'b1) x1: r4 = 4'd1; default: r4 = 4'd3; endcase
    chk("case-item-x-no-match", r4 === 4'd3);
    r4 = 4'd0; case (x1) 1'bx: r4 = 4'd1; default: r4 = 4'd3; endcase
    chk("case-x-x-match", r4 === 4'd1);
    // 12.7 loops: an unknown condition ends the loop
    r4 = 4'd0; while (x1) begin r4 = 4'd1; break; end chk("while-x-false", r4 === 4'd0);
    r4 = 4'd0; for (k = 0; x1 && k < 3; k++) r4 = 4'd1; chk("for-x-false", r4 === 4'd0);
    r4 = 4'd0; do begin r4 = r4 + 4'd1; end while (x1); chk("dowhile-x-false", r4 === 4'd1);
    // 11.4.14 / system functions
    r4 = $countones(v1x0);    chk("countones-ignores-x", r4 === 4'd1);
    r1 = $isunknown(v0x0);    chk("isunknown", r1 === 1'b1);
    r1 = $onehot(v1x0);       chk("onehot-ignores-x", r1 === 1'b1);
    $finish;
  end
endmodule
