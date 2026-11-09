`include "chk.svh"
//@rule 6.16-basic
module r_6_16_basic;
  string a, b, e;
  initial begin
    a = "abc"; b = a; e = "";
    `CHK("6.16-basic", a == "abc" && b == a && e.len() == 0 && a.len() == 3 && a != "abd" && a < "abd" && a > "ab" && "b" > a)
  end
endmodule
//@rule 6.16-init-empty
module r_6_16_init_empty;
  string s;
  initial `CHK("6.16-init-empty", s == "" && s.len() == 0)
endmodule
//@rule 6.16-concat-repl
module r_6_16_concat_repl;
  string a = "ab", b = "cd", c;
  initial begin
    c = {a, b, "ef"}; 
    `CHK("6.16-concat-repl", c == "abcdef" && {2{a}} == "abab" && {a, "x"} == "abx")
  end
endmodule
//@rule 6.16-index
module r_6_16_index;
  string s = "hello";
  initial begin
    s[0] = "J";
    `CHK("6.16-index", s == "Jello" && s[1] == "e" && s[4] == "o")
  end
endmodule
//@rule 6.16-index-oob
module r_6_16_index_oob;
  string s = "ab"; byte c;
  initial begin c = s[5]; s[7] = "z"; `CHK("6.16-index-oob", c == 0 && s == "ab") end
endmodule
//@rule 6.16-null-char
module r_6_16_null_char;
  string s;
  initial begin s = "a\0b"; `CHK("6.16-null-char", s.len() == 2 && s == "ab") end
endmodule
//@rule 6.16-assign-int
module r_6_16_assign_int;
  string s; logic [23:0] r; bit [31:0] w;
  initial begin
    r = 24'h616263; s = r; w = "wxyz";
    `CHK("6.16-assign-int", s == "abc" && w == 32'h7778797a)
  end
endmodule
//@rule 6.16-int-from-string
module r_6_16_int_from_string;
  string s = "ABCD"; logic [31:0] a; bit [15:0] b; logic [47:0] c;
  initial begin a = s; b = s; c = s; `CHK("6.16-int-from-string", a == 32'h41424344 && b == 16'h4344 && c == 48'h0000_4142_4344) end
endmodule
//@rule 6.16.1-len
module r_6_16_1_len;
  string s = "hello";
  string e = "";
  initial `CHK("6.16.1-len", s.len() == 5 && e.len() == 0)
endmodule
//@rule 6.16.2-putc
module r_6_16_2_putc;
  string s = "abc";
  initial begin s.putc(1, "X"); s.putc(5, "Q"); s.putc(-1, "Q"); s.putc(0, 0); `CHK("6.16.2-putc", s == "aXc") end
endmodule
//@rule 6.16.3-getc
module r_6_16_3_getc;
  string s = "abc";
  initial `CHK("6.16.3-getc", s.getc(0) == "a" && s.getc(2) == "c" && s.getc(3) == 0 && s.getc(-1) == 0)
endmodule
//@rule 6.16.4-toupper
module r_6_16_4_toupper;
  string s = "aBc1-z";
  string u;
  initial begin u = s.toupper(); `CHK("6.16.4-toupper", u == "ABC1-Z" && s == "aBc1-z") end
endmodule
//@rule 6.16.5-tolower
module r_6_16_5_tolower;
  string s = "aBc1-Z";
  string u;
  initial begin u = s.tolower(); `CHK("6.16.5-tolower", u == "abc1-z" && s == "aBc1-Z") end
endmodule
//@rule 6.16.6-compare
module r_6_16_6_compare;
  string s = "abc";
  initial `CHK("6.16.6-compare", s.compare("abc") == 0 && s.compare("abd") < 0 && s.compare("abb") > 0 && s.compare("ABC") != 0 && s.compare("ab") > 0 && s.compare("abcd") < 0)
endmodule
//@rule 6.16.7-icompare
module r_6_16_7_icompare;
  string s = "abc";
  initial `CHK("6.16.7-icompare", s.icompare("ABC") == 0 && s.icompare("ABD") < 0 && s.icompare("AbB") > 0)
endmodule
//@rule 6.16.8-substr
module r_6_16_8_substr;
  string s = "hello", t, u, v, w;
  initial begin
    t = s.substr(1, 3); u = s.substr(0, 4); v = s.substr(3, 1); w = s.substr(2, 9);
    `CHK("6.16.8-substr", t == "ell" && u == "hello" && v == "" && w == "")
  end
endmodule
//@rule 6.16.9-atoi
module r_6_16_9_atoi;
  string a = "123", c = "12abc", d = "abc", e = "1_000";
  initial `CHK("6.16.9-atoi", a.atoi() == 123 && c.atoi() == 12 && d.atoi() == 0 && e.atoi() == 1000)
endmodule
//@rule 6.16.9-atoi-no-sign-ws
module r_6_16_9_atoi_no_sign_ws;
  string b = "-45", f = " 7";
  initial `CHK("6.16.9-atoi-no-sign-ws", b.atoi() == 0 && f.atoi() == 0)
endmodule
//@rule 6.16.9-atohex
module r_6_16_9_atohex;
  string a = "ff", b = "1A", c = "xyz", d = "0x10", e = "1_F";
  initial `CHK("6.16.9-atohex", a.atohex() == 255 && b.atohex() == 26 && c.atohex() == 0 && e.atohex() == 31)
endmodule
//@rule 6.16.9-atooct
module r_6_16_9_atooct;
  string a = "17", b = "78", c = "9";
  initial `CHK("6.16.9-atooct", a.atooct() == 15 && b.atooct() == 7 && c.atooct() == 0)
endmodule
//@rule 6.16.9-atobin
module r_6_16_9_atobin;
  string a = "101", b = "102", c = "2";
  initial `CHK("6.16.9-atobin", a.atobin() == 5 && b.atobin() == 2 && c.atobin() == 0)
endmodule
//@rule 6.16.10-atoreal
module r_6_16_10_atoreal;
  string a = "3.25", b = "1e2", c = "x", d = "-0.5";
  initial `CHK("6.16.10-atoreal", a.atoreal() == 3.25 && b.atoreal() == 100.0 && c.atoreal() == 0.0 && d.atoreal() == -0.5)
endmodule
//@rule 6.16.11-itoa
module r_6_16_11_itoa;
  string s;
  initial begin s.itoa(123); `CHK("6.16.11-itoa", s == "123") end
endmodule
//@rule 6.16.11-itoa-neg
module r_6_16_11_itoa_neg;
  string s;
  initial begin s.itoa(-45); `CHK("6.16.11-itoa-neg", s == "-45") end
endmodule
//@rule 6.16.12-hextoa
module r_6_16_12_hextoa;
  string s, t;
  initial begin s.hextoa(255); t.hextoa(16'hAB); `CHK("6.16.12-hextoa", s == "ff" && t == "ab") end
endmodule
//@rule 6.16.13-octtoa
module r_6_16_13_octtoa;
  string s;
  initial begin s.octtoa(64); `CHK("6.16.13-octtoa", s == "100") end
endmodule
//@rule 6.16.14-bintoa
module r_6_16_14_bintoa;
  string s;
  initial begin s.bintoa(5); `CHK("6.16.14-bintoa", s == "101") end
endmodule
//@rule 6.16.15-realtoa
module r_6_16_15_realtoa;
  string s;
  initial begin s.realtoa(3.5); `CHK("6.16.15-realtoa", s.atoreal() == 3.5) end
endmodule
//@rule 6.16-compare-ops
module r_6_16_compare_ops;
  string a = "abc", b = "abd";
  initial `CHK("6.16-compare-ops", a < b && a <= b && b > a && b >= a && a != b && !(a == b) && (a == "abc") && ("abc" == a))
endmodule
//@rule 6.16-inside-expr
module r_6_16_inside_expr;
  string s = "x"; int n;
  initial begin n = (s == "x") ? 1 : 2; `CHK("6.16-inside-expr", n == 1 && (s inside {"x", "y"})) end
endmodule
//@rule 6.16-format-string
module r_6_16_format_string;
  string s;
  initial begin s = $sformatf("%0d-%s-%h", 12, "ab", 8'hF); `CHK("6.16-format-string", s == "12-ab-0f") end
endmodule
//@rule 6.16-assign-literal-nonstring
module r_6_16_assign_literal_nonstring;
  string s; int i; byte b;
  initial begin s = "x"; i = s; b = "A"; `CHK("6.16-assign-literal-nonstring", i == 120 && b == 8'h41) end
endmodule
//@rule 6.16-string-array
module r_6_16_string_array;
  string sa[3]; string q[$]; string aa[string];
  initial begin
    sa[0] = "a"; sa[2] = "c"; q.push_back("x"); q.push_back("y"); aa["k"] = "v";
    `CHK("6.16-string-array", sa[0] == "a" && sa[1] == "" && sa[2] == "c" && q[1] == "y" && aa["k"] == "v")
  end
endmodule
//@rule 6.17-event-basic
module r_6_17_event_basic;
  event e; int n = 0;
  initial begin #1 -> e; #1 ->e; end
  initial forever begin @e; n++; end
  initial begin #5 `CHK("6.17-event-basic", n == 2) end
endmodule
//@rule 6.17-event-triggered
module r_6_17_event_triggered;
  event e; bit b0, b1, b2;
  initial begin b0 = e.triggered; #1 -> e; b1 = e.triggered; #1 b2 = e.triggered; end
  initial begin #3 `CHK("6.17-event-triggered", b0 == 0 && b1 == 1 && b2 == 0) end
endmodule
//@rule 6.17-event-triggered-same-step
module r_6_17_event_triggered_same_step;
  event e; bit ok = 0;
  initial begin #1; -> e; end
  initial begin #1; wait (e.triggered); ok = 1; end
  initial begin #2 `CHK("6.17-event-triggered-same-step", ok) end
endmodule
//@rule 6.17-event-alias
module r_6_17_event_alias;
  event a, b; int n = 0;
  initial begin b = a; end
  initial begin #2 ->a; end
  initial begin #1 @b; n++; end
  initial begin #5 `CHK("6.17-event-alias", n == 1) end
endmodule
//@rule 6.17-event-null
module r_6_17_event_null;
  event a, b;
  initial begin a = null; `CHK("6.17-event-null", a == null && b != null) end
endmodule
//@rule 6.17-event-compare
module r_6_17_event_compare;
  event a, b, c;
  initial begin c = a; `CHK("6.17-event-compare", a == c && a != b && (a == a)) end
endmodule
//@rule 6.17-event-nonblocking-trigger
module r_6_17_event_nonblocking_trigger;
  event a; int n = 0;
  initial begin #1 ->> a; end
  initial begin @a; n++; end
  initial #2 `CHK("6.17-event-nonblocking-trigger", n == 1)
endmodule
