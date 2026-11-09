`define CHK(id, c) if (c) $display("PASS %s", id); else $display("FAIL %s", id);
module t;
  reg a, b, c;
  wire w_and, w_nand, w_or, w_nor, w_xor, w_xnor, w_buf, w_not, w_and3;
  and  g1(w_and, a, b);
  nand g2(w_nand, a, b);
  or   g3(w_or, a, b);
  nor  g4(w_nor, a, b);
  xor  g5(w_xor, a, b);
  xnor g6(w_xnor, a, b);
  buf  g7(w_buf, a);
  not  g8(w_not, a);
  and  g9(w_and3, a, b, c);
  wire bo1, bo2, no1, no2;
  buf  gb(bo1, bo2, a);        // multi-output buf
  not  gn(no1, no2, a);
  // tri-state
  reg en;
  wire t_bif1, t_bif0, t_nif1, t_nif0;
  bufif1 gt1(t_bif1, a, en);
  bufif0 gt2(t_bif0, a, en);
  notif1 gt3(t_nif1, a, en);
  notif0 gt4(t_nif0, a, en);
  // MOS
  wire m_n, m_p, m_rn, m_rp;
  nmos  mn(m_n, a, en);
  pmos  mp(m_p, a, en);
  rnmos mrn(m_rn, a, en);
  rpmos mrp(m_rp, a, en);
  wire cm; reg nc, pc;
  cmos  gc(cm, a, nc, pc);
  // pull
  wire pu, pd; pullup (pu); pulldown (pd);
  initial begin
    a = 0; b = 0; c = 0; en = 1; nc = 1; pc = 0; #1;
    `CHK("28.4.and-00", w_and === 0 && w_nand === 1 && w_or === 0 && w_nor === 1 && w_xor === 0 && w_xnor === 1)
    a = 1; #1;
    `CHK("28.4.and-10", w_and === 0 && w_nand === 1 && w_or === 1 && w_nor === 0 && w_xor === 1 && w_xnor === 0)
    b = 1; #1;
    `CHK("28.4.and-11", w_and === 1 && w_nand === 0 && w_or === 1 && w_nor === 0 && w_xor === 0 && w_xnor === 1)
    a = 1'bx; b = 1; #1;
    `CHK("28.4.and-x1", w_and === 1'bx && w_nand === 1'bx && w_or === 1 && w_nor === 0 && w_xor === 1'bx && w_xnor === 1'bx)
    a = 1'bx; b = 0; #1;
    `CHK("28.4.and-x0", w_and === 0 && w_nand === 1 && w_or === 1'bx && w_nor === 1'bx)
    a = 1'bz; b = 1; #1;
    `CHK("28.4.z-input-as-x", w_and === 1'bx && w_or === 1)
    a = 1; b = 1; c = 0; #1;
    `CHK("28.4.three-input-and", w_and3 === 0)
    c = 1; #1;
    `CHK("28.4.three-input-and-1", w_and3 === 1)
    a = 1; #1;
    `CHK("28.5.buf-not", w_buf === 1 && w_not === 0)
    a = 1'bx; #1;
    `CHK("28.5.buf-not-x", w_buf === 1'bx && w_not === 1'bx)
    a = 1'bz; #1;
    `CHK("28.5.buf-z-to-x", w_buf === 1'bx && w_not === 1'bx)
    a = 0; #1;
    `CHK("28.5.multi-output-buf", bo1 === 0 && bo2 === 0)
    a = 1; #1;
    `CHK("28.5.multi-output-not", no1 === 0 && no2 === 0)
    // 28.6 bufif/notif truth tables
    a = 1; en = 1; #1;
    `CHK("28.6.bufif-enabled", t_bif1 === 1 && t_bif0 === 1'bz && t_nif1 === 0 && t_nif0 === 1'bz)
    en = 0; #1;
    `CHK("28.6.bufif-disabled", t_bif1 === 1'bz && t_bif0 === 1 && t_nif1 === 1'bz && t_nif0 === 0)
    a = 0; en = 1'bx; #1;
    `CHK("28.6.bufif-en-x-data0-gives-L", t_bif1 === 1'bx && t_bif0 === 1'bx)
    a = 1; en = 1; #1;
    // 28.7 MOS
    `CHK("28.7.nmos-on", m_n === 1 && m_rn === 1)
    en = 0; #1;
    `CHK("28.7.nmos-off-z", m_n === 1'bz && m_rn === 1'bz)
    `CHK("28.7.pmos-on", m_p === 1 && m_rp === 1)
    en = 1; #1;
    `CHK("28.7.pmos-off-z", m_p === 1'bz && m_rp === 1'bz)
    // cmos on when nc=1,pc=0
    `CHK("28.9.cmos-on", cm === 1)
    nc = 0; pc = 1; #1;
    `CHK("28.9.cmos-off", cm === 1'bz)
    `CHK("28.10.pullup-pulldown", pu === 1 && pd === 0)
    $finish;
  end
endmodule
