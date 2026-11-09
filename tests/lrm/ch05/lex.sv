`include "chk.svh"
//@rule 5.3-ws
module r_5_3_ws;
  int a, b, c;
  initial begin
    a=1;b	=	2;c
=a+
b;
    `CHK("5.3-ws", c == 3)
  end
endmodule
//@rule 5.3-string-ws
module r_5_3_string_ws;
  string s = "a b	c";
  initial `CHK("5.3-string-ws", s.len() == 5)
endmodule
//@rule 5.4-comments
module r_5_4_comments;
  int a;
  initial begin
    a = 1; // a = 2; /* not a block comment
    /* a = 3; // still inside
       a = 4; */
    a = a + 1; /* x */ a = a + 1; /* // */
    `CHK("5.4-comments", a == 3)
  end
endmodule
//@rule 5.4-nonest
module r_5_4_nonest;
  int a = 0;
  initial begin
    /* outer /* inner */ a = 5; // the first */ ends the comment
    `CHK("5.4-nonest", a == 5)
  end
endmodule
//@rule 5.6-ident
module r_5_6_ident;
  int a_b$c, _x, A1, a1;
  initial begin
    a_b$c = 1; _x = 2; A1 = 3; a1 = 4;
    `CHK("5.6-ident", a_b$c == 1 && _x == 2 && A1 == 3 && a1 == 4)
  end
endmodule
//@rule 5.6-case-sens
module r_5_6_case_sens;
  int abc, ABC;
  initial begin abc = 1; ABC = 2; `CHK("5.6-case-sens", abc == 1 && ABC == 2) end
endmodule
//@rule 5.6.1-escaped
module r_5_6_1_escaped;
  reg \busa+index ;
  reg \-clock ;
  reg [3:0] \a*(b+c) ;
  int \abc , abc2;
  initial begin
    \busa+index = 1; \-clock = 1; \a*(b+c) = 4'd9;
    \abc = 5;
    `CHK("5.6.1-escaped", \busa+index === 1'b1 && \-clock === 1'b1 && \a*(b+c) === 4'd9 && \abc == 5)
  end
endmodule
//@rule 5.6.1-escaped-same
module r_5_6_1_escaped_same;
  int abc;
  initial begin abc = 7; `CHK("5.6.1-escaped-same", \abc == 7) end
endmodule
//@rule 5.6.1-escaped-kw
module r_5_6_1_escaped_kw;
  int \module ;
  initial begin \module = 3; `CHK("5.6.1-escaped-kw", \module == 3) end
endmodule
//@neg 5.6.2-keyword-as-ident
module n; int module; endmodule
//@neg 5.6-ident-digit-first
module n; int 1abc; endmodule
//@neg 5.6.3-unknown-systask
module n; initial $no_such_system_task_xyz; endmodule
//@rule 5.6.3-systask
module r_5_6_3_systask;
  initial begin
    $display("");
    $write("");
    `CHK("5.6.3-systask", $bits(int) == 32 && $clog2(9) == 4 && $signed(4'hF) == -1)
  end
endmodule
//@rule 5.6.4-directive
`define LRMA_FIVE 5
module r_5_6_4_directive;
  initial `CHK("5.6.4-directive", `LRMA_FIVE == 5)
endmodule
//@rule 5.7.1-unsized-dec
module r_5_7_1_unsized_dec;
  initial `CHK("5.7.1-unsized-dec", $bits(659) == 32 && $signed(659) == 659 && -1 < 0)
endmodule
//@rule 5.7.1-bases
module r_5_7_1_bases;
  initial `CHK("5.7.1-bases", 8'b1010_0101 == 8'hA5 && 8'o245 == 8'hA5 && 8'd165 == 8'hA5 && 8'HA5 == 8'hA5 && 8'B10100101 == 8'hA5 && 8'D165 == 8'hA5 && 8'O245 == 8'hA5)
endmodule
//@rule 5.7.1-space
module r_5_7_1_space;
  initial `CHK("5.7.1-space", 8 'h A5 == 8'hA5 && 4 'b 1010 == 4'ha)
endmodule
//@rule 5.7.1-unsized-base
module r_5_7_1_unsized_base;
  initial `CHK("5.7.1-unsized-base", $bits('h5) == 32 && 'h5 == 5 && 'o7 == 7 && 'b11 == 3 && 'd9 == 9 && $bits('hFFFFFFFFF) >= 36)
endmodule
//@rule 5.7.1-xz
module r_5_7_1_xz;
  logic [7:0] a, b, c, d;
  initial begin
    a = 8'bx; b = 8'bz; c = 8'b1x0z; d = 8'h?5;
    `CHK("5.7.1-xz", a === 8'bxxxxxxxx && b === 8'bzzzzzzzz && c === 8'b0000_1x0z && d === 8'bzzzz_0101)
  end
endmodule
//@rule 5.7.1-xz-ext
module r_5_7_1_xz_ext;
  logic [7:0] a, b;
  initial begin
    a = 8'bx1; b = 8'bz0;
    `CHK("5.7.1-xz-ext", a === 8'bxxxxxxx1 && b === 8'bzzzzzzz0)
  end
endmodule
//@rule 5.7.1-trunc
module r_5_7_1_trunc;
  logic [3:0] a; logic [7:0] b;
  initial begin
    a = 4'hFF_F; b = 8'h1_23;
    `CHK("5.7.1-trunc", a === 4'hF && b === 8'h23 && 4'h3F === 4'hF && 6'b11_0000 === 6'b110000)
  end
endmodule
//@rule 5.7.1-zero-ext
module r_5_7_1_zero_ext;
  logic [15:0] a;
  initial begin a = 16'h5; `CHK("5.7.1-zero-ext", a === 16'h0005) end
endmodule
//@rule 5.7.1-unsized-xz
module r_5_7_1_unsized_xz;
  logic [39:0] a, b;
  initial begin
    a = 'bx; b = 'hz;
    `CHK("5.7.1-unsized-xz", a === {40{1'bx}} && b === {40{1'bz}} && $bits('bx) == 32)
  end
endmodule
//@rule 5.7.1-signed
module r_5_7_1_signed;
  initial `CHK("5.7.1-signed", 8'shFF == -1 && 4'sb1000 == -8 && $signed(8'hFF) == -1 && 8'hFF == 255 && 8'sd5 == 5 && 8'sHFF < 0)
endmodule
//@rule 5.7.1-signed-ext
module r_5_7_1_signed_ext;
  logic signed [7:0] a; logic [15:0] b;
  initial begin
    a = 8'shF0; b = a;
    `CHK("5.7.1-signed-ext", b == 16'hFFF0 && 16'sh8000 < 0)
  end
endmodule
//@rule 5.7.1-neg
module r_5_7_1_neg;
  logic [7:0] a;
  initial begin
    a = -8'd1;
    `CHK("5.7.1-neg", a == 8'hFF && -4'd3 == 4'd13)
  end
endmodule
//@rule 5.7.1-underscore
module r_5_7_1_underscore;
  initial `CHK("5.7.1-underscore", 1_000 == 1000 && 8'b1111_0000 == 240 && 16'h_FF == 255 && 8'hF_F == 255)
endmodule
//@rule 5.7.1-unbased
module r_5_7_1_unbased;
  logic [69:0] a, b, c, d;
  initial begin
    a = '1; b = '0; c = 'x; d = 'z;
    `CHK("5.7.1-unbased", a === {70{1'b1}} && b === 70'b0 && c === {70{1'bx}} && d === {70{1'bz}})
  end
endmodule
//@rule 5.7.1-unbased-width
module r_5_7_1_unbased_width;
  logic [3:0] a;
  initial begin a = '1; `CHK("5.7.1-unbased-width", a === 4'hF && ('1 & 8'h0F) == 8'h0F) end
endmodule
//@neg 5.7.1-bad-digit-binary
module n; logic [3:0] a = 4'b102; endmodule
//@neg 5.7.1-bad-digit-octal
module n; logic [3:0] a = 4'o8; endmodule
//@neg 5.7.1-bad-digit-hex
module n; logic [3:0] a = 4'hG; endmodule
//@neg 5.7.1-space-before-base-size-zero
module n; logic [3:0] a = 0'b1; endmodule
//@neg 5.7.1-signed-space
module n; logic [3:0] a = 4's b1; endmodule
//@rule 5.7.2-real-forms
module r_5_7_2_real_forms;
  real a,b,c,d,e,f,g;
  initial begin
    a = 1.2; b = 0.1; c = 2394.26331; d = 1.2E12; e = 1.30e-2; f = 23E10; g = 236.123_763_e-12;
    `CHK("5.7.2-real-forms", a == 1.2 && b == 0.1 && c == 2394.26331 && d == 1200000000000.0 && e == 0.013 && f == 230000000000.0 && g > 2.36e-10 && g < 2.37e-10)
  end
endmodule
//@rule 5.7.2-real-more
module r_5_7_2_real_more;
  real a, b, c;
  initial begin a = 0.1e-0; b = 29E-2; c = 1_0.5; `CHK("5.7.2-real-more", a == 0.1 && b == 0.29 && c == 10.5) end
endmodule
//@rule 5.7.2-real-round
module r_5_7_2_real_round;
  int a, b, c;
  initial begin a = 2.5; b = 2.4; c = -2.5; `CHK("5.7.2-real-round", a == 3 && b == 2 && c == -3) end
endmodule
//@neg 5.7.2-no-leading-digit
module n; real a = .12; endmodule
//@neg 5.7.2-no-trailing-digit
module n; real a = 9.; endmodule
//@neg 5.7.2-no-digit-before-exp
module n; real a = 4.E3; endmodule
//@neg 5.7.2-no-lead-exp
module n; real a = .2e-7; endmodule
//@rule 5.8-time-lit
`timescale 1ns/1ps
module r_5_8_time_lit;
  realtime t0, t1;
  initial begin
    #2.1ns; t0 = $realtime;
    #40ps; t1 = $realtime;
    `CHK("5.8-time-lit", t0 == 2.1 && t1 > 2.139 && t1 < 2.141)
  end
endmodule
//@rule 5.8-time-units
`timescale 1ns/1ps
module r_5_8_time_units;
  realtime a, b, c, d;
  initial begin
    a = 1ns; b = 1us; c = 1ms; d = 500ps;
    `CHK("5.8-time-units", a == 1.0 && b == 1000.0 && c == 1000000.0 && d == 0.5)
  end
endmodule
//@rule 5.8-time-round
`timescale 1ns/1ns
module r_5_8_time_round;
  realtime a;
  initial begin
    #1.5ns; a = $realtime; `CHK("5.8-time-round", a == 2.0)
  end
endmodule
//@rule 5.9-string-width
module r_5_9_string_width;
  initial `CHK("5.9-string-width", $bits("abc") == 24 && $bits("") == 8 && $bits("a") == 8 && "abc" == 24'h616263)
endmodule
//@rule 5.9-string-assign
module r_5_9_string_assign;
  reg [8*4:1] s1, s2; reg [8*2:1] s3;
  initial begin
    s1 = "ab"; s2 = "abcdef"; s3 = "wxyz";
    `CHK("5.9-string-assign", s1 == 32'h00006162 && s2 == "cdef" && s3 == "yz")
  end
endmodule
//@rule 5.9.1-escapes
module r_5_9_1_escapes;
  string s;
  initial begin
    s = "a\nb\tc\\d\"e\vf\ff\ag\101\x41";
    `CHK("5.9.1-escapes", s[1] == 8'h0a && s[3] == 8'h09 && s[5] == "\\" && s[7] == "\"" && s[9] == 8'h0b && s[11] == 8'h0c && s[13] == 8'h07 && s[15] == "A" && s[16] == "A" && s.len() == 17)
  end
endmodule
//@rule 5.9.1-octal-hex
module r_5_9_1_octal_hex;
  initial `CHK("5.9.1-octal-hex", "\101" == "A" && "\x41" == "A" && "\x7e" == "~" && "\60" == "0" && "\0601" == "01")
endmodule
//@rule 5.9.1-other-escape
module r_5_9_1_other_escape;
  string s = "\q\%";
  initial `CHK("5.9.1-other-escape", s == "q%")
endmodule
//@rule 5.9-newline-escape
module r_5_9_newline_escape;
  string s = "ab\
cd";
  initial `CHK("5.9-newline-escape", s == "abcd")
endmodule
//@rule 5.9-triple-quote
module r_5_9_triple_quote;
  string s = """a "q" b
c""";
  initial `CHK("5.9-triple-quote", s.len() == 9 && s[2] == "\"" && s[7] == 8'h0a)
endmodule
//@neg 5.9-newline-in-string
module n; string s = "ab
cd"; endmodule
//@rule 5.10-struct-lit
module r_5_10_struct_lit;
  typedef struct { int a; byte b; logic [3:0] c; } st_t;
  st_t s1, s2, s3, s4;
  initial begin
    s1 = '{1, 2, 4'hA};
    s2 = '{a: 3, c: 4'h5, b: 7};
    s3 = '{default: 9};
    s4 = '{int: 4, byte: 5, default: 6};
    `CHK("5.10-struct-lit", s1.a == 1 && s1.b == 2 && s1.c == 4'hA && s2.a == 3 && s2.b == 7 && s2.c == 5 && s3.a == 9 && s3.b == 9 && s3.c == 9 && s4.a == 4 && s4.b == 5 && s4.c == 6)
  end
endmodule
//@rule 5.10-struct-nested
module r_5_10_struct_nested;
  typedef struct { int x; struct { int p; int q; } in; } o_t;
  o_t o;
  initial begin o = '{1, '{2, 3}}; `CHK("5.10-struct-nested", o.x == 1 && o.in.p == 2 && o.in.q == 3) end
endmodule
//@rule 5.10-struct-packed-lit
module r_5_10_struct_packed_lit;
  typedef struct packed { logic [3:0] a; logic [3:0] b; } p_t;
  p_t p;
  initial begin p = '{a: 4'h1, b: 4'h2}; `CHK("5.10-struct-packed-lit", p == 8'h12) end
endmodule
//@neg 5.10-struct-missing-member
module n; typedef struct { int a; int b; } s_t; s_t s = '{a: 1}; endmodule
//@neg 5.10-struct-too-many
module n; typedef struct { int a; int b; } s_t; s_t s = '{1, 2, 3}; endmodule
//@neg 5.10-struct-unknown-member
module n; typedef struct { int a; int b; } s_t; s_t s = '{a: 1, c: 2}; endmodule
//@rule 5.11-array-lit
module r_5_11_array_lit;
  int a[3], b[2][2], c[4], d[4], e[5];
  initial begin
    a = '{1, 2, 3};
    b = '{'{1, 2}, '{3, 4}};
    c = '{4{7}};
    d = '{default: 5};
    e = '{0: 10, 2: 30, default: 0};
    `CHK("5.11-array-lit", a[0] == 1 && a[2] == 3 && b[0][1] == 2 && b[1][0] == 3 && c[3] == 7 && c[0] == 7 && d[2] == 5 && e[0] == 10 && e[1] == 0 && e[2] == 30 && e[4] == 0)
  end
endmodule
//@rule 5.11-array-repl-nested
module r_5_11_array_repl_nested;
  int a[2][3];
  initial begin a = '{2{'{1, 2, 3}}}; `CHK("5.11-array-repl-nested", a[1][2] == 3 && a[0][0] == 1) end
endmodule
//@rule 5.11-array-typekey
module r_5_11_array_typekey;
  int a[4];
  initial begin a = '{int: 8}; `CHK("5.11-array-typekey", a[0] == 8 && a[3] == 8) end
endmodule
//@neg 5.11-array-wrong-count
module n; int a[3] = '{1, 2}; endmodule
//@rule 5.12-attr-decl-stmt
module r_5_12_attr_decl_stmt;
  (* keep = 1, other *) logic [3:0] a;
  (* mark *) int b;
  initial begin
    (* fsm_state *) a = 4'h3;
    (* mark2 *) b = 4;
    `CHK("5.12-attr-decl-stmt", a == 3 && b == 4)
  end
endmodule
//@rule 5.12-attr-operator
module r_5_12_attr_operator;
  int b, c, d;
  initial begin
    b = 5 + (* sum *) 6;
    c = b > (* neg *) 3 ? 1 : 2;
    d = (b == 11) ? (* sel *) 7 : 8;
    `CHK("5.12-attr-operator", b == 11 && c == 1 && d == 7)
  end
endmodule
//@rule 5.12-attr-case-if
module r_5_12_attr_case_if;
  int b = 0; logic [3:0] a = 3;
  initial begin
    (* full_case, parallel_case *) case (a) 4'h3: b = b + 1; default: b = 0; endcase
    (* weight = 3 *) if (a == 3) b = b + 1;
    `CHK("5.12-attr-case-if", b == 2)
  end
endmodule
//@rule 5.12-attr-call
module r_5_12_attr_call;
  function int f(int x); return x + 1; endfunction
  int b;
  initial begin b = f (* mark *) (4); `CHK("5.12-attr-call", b == 5) end
endmodule
//@rule 5.12-attr-default-value
module r_5_12_attr_default_value;
  (* a, b = 2 *) (* c = "str" *) int x;
  initial begin x = 4; `CHK("5.12-attr-default-value", x == 4) end
endmodule
//@rule 5.12-attr-ports
(* attr_mod *) module r_5_12_attr_ports ((* pin *) input logic i = 1'b0);
  initial `CHK("5.12-attr-ports", 1)
endmodule
//@rule 5.13-builtin-methods
module r_5_13_builtin_methods;
  string s = "hello";
  typedef enum {A, B, C} e_t;
  e_t e;
  int q[$] = '{1, 2, 3};
  initial begin
    e = A;
    `CHK("5.13-builtin-methods", s.len() == 5 && s.len == 5 && e.next() == B && e.name() == "A" && q.size() == 3 && q.size == 3)
  end
endmodule
