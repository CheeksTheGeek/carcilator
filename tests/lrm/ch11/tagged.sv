`include "chk.svh"
// Tagged unions (7.3.2, 11.9) and pattern matching (12.6): the examples of the LRM text.
//@rule 11.9-tagged-vint
module r_11_9_tagged_vint;
  typedef union tagged { void Invalid; int Valid; } VInt;
  VInt vi1, vi2; int out1, out2; bit is_valid1, is_invalid2, is_invalid1;
  initial begin
    vi1 = tagged Valid (23 + 34); vi2 = tagged Invalid;
    is_valid1 = 0; is_invalid2 = 0; is_invalid1 = 0;
    if (vi1 matches tagged Valid) is_valid1 = 1;
    if (vi2 matches tagged Invalid) is_invalid2 = 1;
    if (vi1 matches tagged Invalid) is_invalid1 = 1;
    out1 = vi1.Valid;
    `CHK("11.9-tagged-vint/tags", is_valid1 && is_invalid2 && !is_invalid1)
    `CHK("11.9-tagged-vint/member-read", out1 == 57)
  end
endmodule
//@rule 11.9-tagged-instr
module r_11_9_tagged_instr;
  typedef union tagged {
    struct { bit [4:0] reg1, reg2, regd; } Add;
    union tagged { bit [9:0] JmpU; struct { bit [1:0] cc; bit [9:0] addr; } JmpC; } Jmp;
  } Instr;
  Instr i1, i2, i3; bit e = 1; bit [4:0] e1 = 7, e2 = 9, ed = 11; int pc = 100; int rf [32]; int addr_seen;
  initial begin
    i1 = ( e ? tagged Add '{ e1, 4, ed } : tagged Add '{ reg2:e2, regd:3, reg1:19 });
    i2 = tagged Jmp (tagged JmpU 239);
    i3 = tagged Jmp (tagged JmpC '{ 2, 83 });
    for (int k = 0; k < 32; k++) rf[k] = k;
    case (i1) matches
      tagged Add '{.r1, .r2, .rd} &&& (rd != 0) : rf[rd] = rf[r1] + rf[r2];
      tagged Jmp .j : pc = 0;
    endcase
    `CHK("11.9-tagged-instr/add-fields", rf[11] == 11 && (rf[7] + rf[4]) == 11)
    case (i2) matches
      tagged Add .s: pc = -1;
      tagged Jmp .j : case (j) matches
                        tagged JmpU .a        : pc = pc + a;
                        tagged JmpC '{.c, .a} : pc = -2;
                      endcase
    endcase
    `CHK("11.9-tagged-instr/jmpu", pc == 339)
    case (i3) matches
      tagged Add .s: pc = -1;
      tagged Jmp .j : case (j) matches
                        tagged JmpU .a        : pc = -3;
                        tagged JmpC '{.c, .a} : begin pc = a; addr_seen = c; end
                      endcase
    endcase
    `CHK("11.9-tagged-instr/jmpc", pc == 83 && addr_seen == 2)
    i1 = ( !e ? tagged Add '{ e1, 4, ed } : tagged Add '{ reg2:e2, regd:3, reg1:19 });
    case (i1) matches
      tagged Add '{.r1, .r2, .rd} : begin addr_seen = r1 * 10000 + r2 * 100 + rd; end
      default: addr_seen = -1;
    endcase
    `CHK("11.9-tagged-instr/named-members", addr_seen == 19 * 10000 + 9 * 100 + 3)
  end
endmodule
//@rule 11.9-tagged-wildcard-constant
module r_11_9_tagged_wildcard_constant;
  typedef union tagged {
    struct { bit [4:0] reg1, reg2, regd; } Add;
    union tagged { bit [9:0] JmpU; struct { bit [1:0] cc; bit [9:0] addr; } JmpC; } Jmp;
  } Instr;
  Instr a, b; int r1, r2;
  initial begin
    a = tagged Add '{ 1, 2, 0 }; b = tagged Add '{ 1, 2, 5 };
    r1 = 0; r2 = 0;
    case (a) matches
      tagged Add '{.*, .*, 0} : r1 = 1;
      tagged Add '{.x, .y, .z} : r1 = 2;
    endcase
    case (b) matches
      tagged Add '{.*, .*, 0} : r2 = 1;
      tagged Add '{.x, .y, .z} : r2 = 2 + z;
    endcase
    `CHK("11.9-tagged-wildcard-constant", r1 == 1 && r2 == 7)
  end
endmodule
//@rule 11.9-tagged-struct-pattern-no-union
module r_11_9_tagged_struct_pattern_no_union;
  typedef struct { bit [4:0] r1, r2, rd; } S;
  S s; int k;
  initial begin
    s = '{3, 4, 0};
    case (s) matches '{.*, .*, 0}: k = 1; '{.r1, .r2, .rd}: k = 2; endcase
    `CHK("11.9-tagged-struct-pattern-no-union/zero", k == 1)
    s = '{3, 4, 6};
    case (s) matches '{.*, .*, 0}: k = 1; '{.r1, .r2, .rd}: k = 2 + r1 + r2 + rd; endcase
    `CHK("11.9-tagged-struct-pattern-no-union/other", k == 15)
  end
endmodule
//@rule 11.9-tagged-named-struct-pattern
module r_11_9_tagged_named_struct_pattern;
  typedef struct { bit [4:0] reg1, reg2, regd; } S;
  typedef union tagged { S Add; bit [9:0] Jmp; } Instr;
  S s; Instr i; int r1, r2, r3, r4, r5, r6;
  initial begin
    s = '{1, 2, 3}; i = tagged Add '{1, 2, 3};
    // named members in another order (LRM 12.6.1 example 6)
    case (s) matches '{regd: .d, reg1: .a, reg2: .b}: r1 = a * 100 + b * 10 + d; endcase
    case (i) matches tagged Add '{reg2:.p2,regd:.pd,reg1:.p1} &&& (pd != 0): r2 = p1 * 100 + p2 * 10 + pd; endcase
    // omitted members are ignored
    case (s) matches '{reg2: .b}: r3 = b; endcase
    case (i) matches tagged Add '{reg1: .a, regd: .d}: r4 = a * 10 + d; endcase
    // constant and wildcard patterns inside a named pattern
    case (s) matches '{reg1: 1, reg2: .b, regd: .*}: r5 = b; default: r5 = -1; endcase
    case (s) matches '{reg1: 9, reg2: .b, regd: .*}: r6 = b; default: r6 = -1; endcase
    `CHK("11.9-tagged-named-struct-pattern/reordered", r1 == 123 && r2 == 123)
    `CHK("11.9-tagged-named-struct-pattern/omitted", r3 == 2 && r4 == 13)
    `CHK("11.9-tagged-named-struct-pattern/constant", r5 == 2 && r6 == -1)
  end
endmodule
//@rule 11.9-tagged-casez-casex-matches
module r_11_9_tagged_casez_casex_matches;
  logic [3:0] x; int a, b, c, d;
  // casez/casex ... matches: the x/z bits of a constant pattern are wildcards; a plain case matches is exact
  initial begin
    x = 4'b1011; casez (x) matches 4'b1?1?: a = 1; default: a = 2; endcase
    x = 4'b0011; casex (x) matches 4'b1x1x: b = 1; default: b = 2; endcase
    x = 4'b1111; case (x) matches 4'b1111: c = 1; default: c = 2; endcase
    x = 4'b1110; case (x) matches 4'b1111: d = 1; default: d = 2; endcase
    `CHK("11.9-tagged-casez-casex-matches", a == 1 && b == 2 && c == 1 && d == 2)
  end
endmodule
//@rule 11.9-tagged-members-real-array
module r_11_9_tagged_members_real_array;
  typedef union tagged { int I; real R; shortreal S; bit [7:0] Arr [3]; void N; } u_t;
  u_t u; real r; shortreal s; int i; int out; bit [7:0] a2;
  initial begin
    u = tagged R 3.25; r = u.R; `CHK("11.9-tagged-members-real-array/real", r == 3.25)
    u = tagged S 1.5; s = u.S; `CHK("11.9-tagged-members-real-array/shortreal", s == 1.5)
    u = tagged Arr '{1, 2, 3}; a2 = u.Arr[1]; `CHK("11.9-tagged-members-real-array/array", a2 == 2)
    u = tagged I -5; i = u.I; `CHK("11.9-tagged-members-real-array/int", i == -5)
    out = 0; case (u) matches tagged R .x: out = 1; tagged I .x: out = x; default: out = 99; endcase
    `CHK("11.9-tagged-members-real-array/match-int", out == -5)
    u = tagged R 2.5; out = 0; case (u) matches tagged R .x: out = int'(x * 2.0); tagged I .x: out = x; default: out = 99; endcase
    `CHK("11.9-tagged-members-real-array/match-real", out == 5)
    u = tagged N; out = 0; case (u) matches tagged N: out = 7; default: out = 99; endcase
    `CHK("11.9-tagged-members-real-array/void", out == 7)
  end
endmodule
//@rule 11.9-tagged-packed
module r_11_9_tagged_packed;
  typedef union tagged packed { logic [3:0] A; logic [3:0] B; void C; } u_t;
  typedef union tagged packed { void Invalid; int Valid; } vint_t;
  u_t u; vint_t v; bit isb, isc, isa; logic [3:0] got;
  initial begin
    u = tagged B 4'h5; isb = 0; isa = 0; isc = 0;
    if (u matches tagged B) isb = 1;
    if (u matches tagged A) isa = 1;
    got = u.B;
    `CHK("11.9-tagged-packed/size", $bits(u) == 6 && $bits(v) == 33)
    `CHK("11.9-tagged-packed/tag-member", isb && !isa && got == 4'h5)
    u = tagged C; if (u matches tagged C) isc = 1;
    `CHK("11.9-tagged-packed/void", isc)
    v = tagged Valid 32'h1234_5678;
    `CHK("11.9-tagged-packed/layout-valid", v[32] == 1'b1 && v[31:0] == 32'h1234_5678)
    v = tagged Invalid;
    `CHK("11.9-tagged-packed/layout-invalid", v[32] == 1'b0)
    u = tagged B 4'hA;
    `CHK("11.9-tagged-packed/tag-msbs", u[5:4] == 2'b01 && u[3:0] == 4'hA)
  end
endmodule
//@rule 11.9-tagged-member-assign
module r_11_9_tagged_member_assign;
  typedef union tagged { int I; bit [7:0] B; void N; } u_t;
  u_t u; int got; bit [7:0] gb;
  initial begin
    u = tagged I 5; u.I = 9; got = u.I;
    `CHK("11.9-tagged-member-assign/write-int", got == 9)
    u = tagged B 8'h11; u.B = 8'h22; gb = u.B;
    `CHK("11.9-tagged-member-assign/write-byte", gb == 8'h22)
  end
endmodule
//@rule 11.9-tagged-matches-guards
module r_11_9_tagged_matches_guards;
  typedef union tagged { void Invalid; int Valid; } VInt;
  VInt v; int r; int a, b;
  function automatic int classify(VInt x);
    int out;
    case (x) matches
      tagged Invalid: out = -1;
      tagged Valid .n &&& (n < 0): out = -2;
      tagged Valid .n &&& (n == 0): out = 0;
      tagged Valid .n: out = n;
    endcase
    return out;
  endfunction
  initial begin
    v = tagged Invalid; a = classify(v);
    v = tagged Valid (-4); b = classify(v);
    `CHK("11.9-tagged-matches-guards/a", a == -1 && b == -2)
    v = tagged Valid 0; a = classify(v);
    v = tagged Valid 33; b = classify(v);
    `CHK("11.9-tagged-matches-guards/b", a == 0 && b == 33)
    v = tagged Valid 8;
    r = v matches tagged Valid .n &&& n > 5 ? n * 2 : -9; `CHK("11.9-tagged-matches-guards/cond-true", r == 16)
    r = v matches (tagged Invalid) ? 1 : -9; `CHK("11.9-tagged-matches-guards/cond-false", r == -9)
    if (v matches tagged Valid .n &&& n > 100) r = 1; else if (v matches tagged Valid .m &&& m < 100) r = m; else r = -1;
    `CHK("11.9-tagged-matches-guards/if-chain", r == 8)
  end
endmodule
//@rule 11.9-tagged-wrong-member-read-error
module r_11_9_tagged_wrong_member_read_error;
  typedef union tagged { int A; real B; } u_t; u_t u; int x; real y;
  // Reading the member the tag does not select is a run-time error (7.3.2): reported as a fatal
  // error, exit status 1 (sv-tests 11.9--tagged_union_member_access_inv expects the run to fail).
  // It ends the whole design run, so the read happens only with `+tagged_wrong_member`, which
  // tests/lrm/run.py does not pass: the chunk checks that the legal read next to it works.
  initial begin
    u = tagged A 5;
    if ($test$plusargs("tagged_wrong_member")) y = u.B;
    x = u.A;
    `CHK("11.9-tagged-wrong-member-read-error", x == 5)
  end
endmodule
//@neg 11.9-tagged-unknown-member
module n; typedef union tagged { int A; real B; } u_t; u_t u; initial u = tagged C 5; endmodule
//@neg 11.9-tagged-void-with-value
module n; typedef union tagged { void N; int A; } u_t; u_t u; initial u = tagged N 5; endmodule
//@neg 11.9-matches-in-expression
module n; typedef union tagged { int A; void N; } u_t; u_t u; bit b; initial b = (u matches tagged A) && 1; endmodule
