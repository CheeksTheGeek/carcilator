// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//
// E2E-ETH BASE-R FEC, receive side (IEEE 802.3-2022 Clause 74): the testbench is the line: a FEC block per clock group made of 32 random 66-bit blocks, the parity of 74.7.1 and the PN-2112
// scrambler (the reference encoder in this file), with a script of errors: three good blocks and one bad before the lock, four good blocks (lock), seven bad blocks and a good one, eight bad
// blocks in a row (unlock), then, locked again, bursts of 1 .. 11 bits (corrected), a burst of 12 bits, two bursts and a 40 bit burst (uncorrectable). The reference receiver
// (eth_fec_rx.sv) delivers the blocks and the FEC lock; the Carcilator monitor eth_fecrx_mon compares them with the models of crates/eth (`FecRxJudge`: ETH-F4 error indication, ETH-F5
// correction, ETH-F6 lock diagram).
//
//   +PHY=n +IND=n +LOCKN=n +LOCKM=n +FAULT=250 / 251 / 252 (eth_fec_rx.sv)
`timescale 1ps/1ps

module tb;
  parameter longint WATCH_US = 4000;
  localparam [31:0] GLOW = 32'h00A00805;

  logic clk = 1'b0;
  always #3200 clk = ~clk;

  logic [7:0] fault;
  integer fv;
  initial begin
    fault = 8'd0;
    if ($value$plusargs("FAULT=%d", fv)) fault = fv[7:0];
  end

  reg [2111:0] sent, rxw, pn;
  reg start, fin;
  wire [2111:0] outb;
  wire lock, valid;
  eth_fec_rx dut (.clk(clk), .fault(fault), .start(start), .rx(rxw), .out(outb), .lock(lock), .valid(valid));

  reg [31:0] r;
  function automatic [31:0] xs(input [31:0] x);
    reg [31:0] y;
    begin
      y = x ^ (x << 13);
      y = y ^ (y >> 17);
      y = y ^ (y << 5);
      xs = y;
    end
  endfunction

  reg [57:0] s;
  reg [2079:0] msgb;
  reg [31:0] rr;
  reg f, o;
  reg [63:0] pay;
  reg [1:0] hdr;
  integer b, k, i, ii, nb, nbursts, blen, off, mode;
  reg [2111:0] cw;
  reg [63:0] pat;

  // one burst of `len` bits (first and last bit set) at bit offset `o`
  task burst(input integer o, input integer len);
    integer q;
    begin
      r = xs(r); r = xs(r);
      pat = {r, xs(r)};
      pat[0] = 1'b1; pat[len - 1] = 1'b1;
      for (q = 0; q < len; q = q + 1) if (pat[q]) cw[o + q] = ~cw[o + q];
    end
  endtask

  initial begin
    start = 1'b0; fin = 1'b0; sent = 0; rxw = 0; r = 32'h13579BDF;
    for (i = 0; i < 58; i = i + 1) s[i] = (((57 - i) % 2) == 0);
    for (i = 0; i < 2112; i = i + 1) begin
      pn[i] = s[38] ^ s[57];
      o = pn[i];
      s = {s[56:0], o};
    end
    #(10 * 6400);
    nb = 66;
    for (b = 0; b < nb; b = b + 1) begin
      // 32 random blocks: the transcoded message of 2080 bits
      for (k = 0; k < 32; k = k + 1) begin
        r = xs(r); pay[31:0] = r; r = xs(r); pay[63:32] = r;
        r = xs(r);
        hdr = r[3] ? 2'b10 : 2'b01;
        sent[66 * k +: 66] = {pay, hdr};
        msgb[65 * k] = hdr[1] ^ pay[8];
        for (i = 0; i < 64; i = i + 1) msgb[65 * k + 1 + i] = pay[i];
      end
      // the parity of x^32 m(x) mod g(x), the first bit the highest power
      rr = 32'd0;
      for (i = 0; i < 2080; i = i + 1) begin
        f = rr[31] ^ msgb[i];
        rr = {rr[30:0], 1'b0};
        if (f) rr = rr ^ GLOW;
      end
      for (i = 0; i < 2080; i = i + 1) cw[i] = msgb[i];
      for (i = 0; i < 32; i = i + 1) cw[2080 + i] = rr[31 - i];
      // the script of errors
      if (b == 3) burst(100, 3);
      if (b >= 8 && b <= 14) burst(200 + 50 * b, b - 7);
      if (b >= 16 && b <= 23) burst(300 + 40 * (b - 16), 2 + (b - 16) % 5);
      if (b == 27) burst(900, 2);
      if (b >= 32 && b <= 52 && b % 2 == 0) burst(40 + 90 * ((b - 32) / 2), (b - 32) / 2 + 1);
      if (b == 54) burst(1000, 12);
      if (b == 56) begin burst(100, 3); burst(1500, 4); end
      if (b == 58) burst(700, 40);
      if (b == 60) burst(5, 13);
      if (b == 62) burst(2090, 22);
      cw = cw ^ pn;
      rxw = cw;
      #(2 * 6400);
      start = 1'b1; #6400; start = 1'b0;
      #(3 * 6400);
    end
    fin = 1'b1;
  end

  wire [31:0] viol;
  wire done;
  eth_fecrx_mon mon (.clk(clk), .sent(sent), .rx(rxw), .out(outb), .lock(lock), .valid(valid), .ext_done(fin), .viol(viol), .done(done));

  initial begin
    #(WATCH_US * 1000000);
    $display("ETH E2E FAIL: watchdog (%0d us) viol=%0d", WATCH_US, viol);
    $finish;
  end
endmodule
