`define CHK(id, c) if (c) $display("PASS %s", id); else $display("FAIL %s", id);
primitive and2 (out, a, b);
  output out; input a, b;
  table
    0 0 : 0;
    0 1 : 0;
    1 0 : 0;
    1 1 : 1;
    x 0 : 0;
    0 x : 0;
    1 x : x;
    x 1 : x;
    x x : x;
  endtable
endprimitive
primitive mux2 (out, s, a, b);
  output out; input s, a, b;
  table
    0 0 ? : 0;
    0 1 ? : 1;
    1 ? 0 : 0;
    1 ? 1 : 1;
    x 0 0 : 0;
    x 1 1 : 1;
  endtable
endprimitive
primitive latch (q, d, en);
  output q; reg q; input d, en;
  table
    1 1 : ? : 1;
    0 1 : ? : 0;
    ? 0 : ? : -;
  endtable
endprimitive
primitive dff (q, d, clk);
  output q; reg q; input d, clk;
  initial q = 1'b0;
  table
    0 (01) : ? : 0;
    1 (01) : ? : 1;
    ? (1?) : ? : -;
    ? (?0) : ? : -;
    (??) ? : ? : -;
  endtable
endprimitive
primitive jkff (q, j, k, clk);
  output q; reg q; input j, k, clk;
  table
    0 0 r : ? : -;
    0 1 r : ? : 0;
    1 0 r : ? : 1;
    1 1 r : 0 : 1;
    1 1 r : 1 : 0;
    ? ? n : ? : -;
    * ? ? : ? : -;
    ? * ? : ? : -;
  endtable
endprimitive
primitive tog (q, clk, rst);
  output q; reg q; input clk, rst;
  table
    ?  1  : ? : 0;
    r  0  : 0 : 1;
    r  0  : 1 : 0;
    (1x) 0 : ? : -;
    n  0  : ? : -;
    ?  (10) : ? : -;
  endtable
endprimitive
primitive seqinit (q, d, clk);
  output q; reg q; input d, clk;
  initial q = 1'b1;
  table
    ? (01) : ? : -;
  endtable
endprimitive
primitive mixed (q, d, clk, en);
  output q; reg q; input d, clk, en;
  table
    // edge-sensitive
    0 (01) 1 : ? : 0;
    1 (01) 1 : ? : 1;
    // level-sensitive overrides: en=0 forces clear
    ? ? 0 : ? : 0;
    ? (?0) 1 : ? : -;
  endtable
endprimitive
module t;
  reg a, b, s, d, en, clk, j, k, rst;
  wire o_and, o_mux, o_lat, o_dff, o_jk, o_tog, o_init, o_mix;
  and2 u1 (o_and, a, b);
  mux2 u2 (o_mux, s, a, b);
  latch u3 (o_lat, d, en);
  dff u4 (o_dff, d, clk);
  jkff u5 (o_jk, j, k, clk);
  tog u6 (o_tog, clk, rst);
  seqinit u7 (o_init, d, clk);
  mixed u8 (o_mix, d, clk, en);

  initial begin
    a = 0; b = 0; s = 0; d = 0; en = 0; clk = 0; j = 0; k = 0; rst = 0; #1;
    `CHK("29.4.comb-table-00", o_and === 0)
    a = 1; b = 1; #1;
    `CHK("29.4.comb-table-11", o_and === 1)
    a = 1'bx; b = 0; #1;
    `CHK("29.4.comb-table-x0", o_and === 0)
    a = 1; b = 1'bx; #1;
    `CHK("29.4.comb-table-1x", o_and === 1'bx)
    a = 1'bz; b = 1; #1;
    `CHK("29.4.z-input-treated-as-x", o_and === 1'bx)
    a = 1; b = 0; s = 1; #1;
    `CHK("29.4.mux-select-1", o_mux === 0)
    s = 0; a = 1; b = 0; #1;
    `CHK("29.4.mux-select-0-question", o_mux === 1)
    // no matching entry in a table: output x
    s = 1'bx; a = 1; b = 0; #1;
    `CHK("29.4.no-matching-entry-gives-x", o_mux === 1'bx)
    // level-sensitive latch
    d = 1; en = 1; #1;
    `CHK("29.5.latch-transparent", o_lat === 1)
    en = 0; d = 0; #1;
    `CHK("29.5.latch-hold-dash", o_lat === 1)
    en = 1; #1;
    `CHK("29.5.latch-follow", o_lat === 0)
    // edge-sensitive dff
    d = 1; clk = 0; #1; clk = 1; #1;
    `CHK("29.6.dff-posedge-captures", o_dff === 1)
    d = 0; #1;
    `CHK("29.6.dff-data-change-no-effect", o_dff === 1)
    clk = 0; #1;
    `CHK("29.6.dff-negedge-no-effect", o_dff === 1)
    clk = 1; #1;
    `CHK("29.6.dff-posedge-captures-0", o_dff === 0)
    // jk
    j = 1; k = 1; clk = 0; #1; clk = 1; #1;
    // initial values 29.7
    `CHK("29.7.udp-initial-value-1", o_init === 1)
    // 29.8 UDP instance with array
    $finish;
  end
endmodule
