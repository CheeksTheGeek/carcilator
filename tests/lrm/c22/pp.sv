`define CHK(id, c) if (c) $display("PASS %s", id); else $display("FAIL %s", id);
`define ADD(a, b=2) ((a)+(b))
`define STR(x) `"x`"
`define CAT(a,b) a``b
`define EMPTY
`define MULTI(x) x + \
   1
`define NEST(x) `ADD(x, 10)
`define DQ(x) `"a``x``b`"
`define ESC(x) `"\`"x\`"`"
`define LNO `__LINE__
`define PARENARG(a) a
`undef EMPTY
`ifdef EMPTY
  `define FAIL_ifdef 1
`endif
`ifndef EMPTY
  `define OK_ifndef 1
`endif
`ifdef NOPE
  `define F1
`elsif OK_ifndef
  `define ELSIF_OK 1
`else
  `define F2
`endif
`ifdef FAIL_ifdef
 bogus ( 
`endif
module t;
  int FOOBAR = 7;
  string s;
  initial begin
    `CHK("22.5.1.define-args", `ADD(1, 2) == 3)
    `CHK("22.5.1.define-default-arg", `ADD(5) == 7)
    s = `STR(hello world);
    `CHK("22.5.1.stringify", s == "hello world")
    `CHK("22.5.1.token-paste", `CAT(FOO, BAR) == 7)
    `CHK("22.5.1.multiline", `MULTI(2) == 3)
    `CHK("22.5.1.nested-macro", `NEST(1) == 11)
    s = `DQ(X);
    `CHK("22.5.1.paste-in-string", s == "aXb")
`ifdef FAIL_ifdef
    `CHK("22.6.ifdef-undefined-skipped", 0)
`else
    `CHK("22.6.ifdef-undefined-skipped", 1)
`endif
`ifdef ELSIF_OK
    `CHK("22.6.elsif", 1)
`else
    `CHK("22.6.elsif", 0)
`endif
    `CHK("22.13.__LINE__", `__LINE__ > 30)
    `CHK("22.13.__FILE__", `__FILE__ != "")
    s = `__FILE__;
    `CHK("22.13.__FILE__-is-string", s.len() > 2)
`line 500 "fake.sv" 0
    `CHK("22.12.line-directive", `__LINE__ == 500)
    s = `__FILE__;
    `CHK("22.12.line-file", s == "fake.sv")
`line 20 "pp.sv" 2
    $finish;
  end
endmodule
