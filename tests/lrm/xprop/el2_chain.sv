// Reduction of the VeeR-EL2 hello X chain (v8-xchain). The testbench leaves jtag_* undriven: a `logic` variable nothing
// writes is X for ever (6.8), the JTAG TAP's flops are clocked by it and reset by it (an x never makes the negedge
// that 9.4.2 requires), so its write-enable register stays X, crosses the core-clock synchroniser, reaches the
// debug-module register through `en ? din : dout` (11.4.11: x condition merges bitwise, 0 vs x is x), becomes
// dbg_halt_req and from there take_halt. Every step is LRM-exact; driving the pins (the `fixed` instance) removes it.
module tap (input logic tck, input logic trst, input logic tdi, output logic wr_en);
  logic dr;
  always @(posedge tck or negedge trst) if (!trst) dr <= 1'b0; else dr <= tdi;
  assign wr_en = dr;
endmodule

module chain (input logic clk, input logic rst_l, input logic tck, input logic trst, input logic tdi,
              output logic halt_req, output logic take_halt, output logic [2:0] steps);
  logic wr_en, w0, w1, w2, c_wr_en, reg31, wren_q, dhf, dhn, halted;
  tap t (.tck, .trst, .tdi, .wr_en);
  // synchroniser (reset by the core reset, so it reads 0 during reset)
  always @(posedge clk or negedge rst_l) if (!rst_l) {w2, w1, w0} <= 3'b0; else {w2, w1, w0} <= {w1, w0, wr_en};
  assign c_wr_en = w1 & ~w2;
  // rvdffs: din when enabled else hold, written as a conditional so an x enable merges
  logic din31 = 1'b1;
  always @(posedge clk or negedge rst_l) if (!rst_l) reg31 <= 1'b0; else reg31 <= c_wr_en ? din31 : reg31;
  always @(posedge clk or negedge rst_l) if (!rst_l) wren_q <= 1'b0; else wren_q <= c_wr_en;
  assign halt_req = wren_q & reg31;
  assign dhn = halt_req | (dhf & ~halted);
  always @(posedge clk or negedge rst_l) if (!rst_l) dhf <= 1'b0; else dhf <= dhn;
  assign halted = 1'b0;
  assign take_halt = dhf;
  assign steps = {w1, wren_q, reg31};
endmodule

module xprop_el2_chain;
  logic clk = 0, rst_l = 1;
  always #5 clk = ~clk;
  logic tck_u, trst_u, tdi_u;                     // never assigned, like tb_top's jtag_* pins
  logic tck_f = 0, trst_f = 1, tdi_f = 0;         // driven by the testbench fix: trst_n pulses low, which resets the TAP
  initial #1 trst_f = 0;
  logic hr_u, th_u, hr_f, th_f; logic [2:0] s_u, s_f;
  chain undriven (.clk, .rst_l, .tck(tck_u), .trst(trst_u), .tdi(tdi_u), .halt_req(hr_u), .take_halt(th_u), .steps(s_u));
  chain fixed    (.clk, .rst_l, .tck(tck_f), .trst(trst_f), .tdi(tdi_f), .halt_req(hr_f), .take_halt(th_f), .steps(s_f));
  initial begin
    #2 rst_l = 0; #28 rst_l = 1;                  // reset 2..30 (async, like the EL2 testbench)
    #10;
    if (th_u === 1'b0 && th_f === 1'b0) $display("PASS chain-clean-after-reset"); else $display("FAIL chain-clean-after-reset %b %b", th_u, th_f);
    #40;
    if (th_u === 1'bx) $display("PASS chain-undriven-x-reaches-take-halt"); else $display("FAIL chain-undriven-x-reaches-take-halt %b", th_u);
    if (hr_u === 1'bx) $display("PASS chain-undriven-x-halt-req"); else $display("FAIL chain-undriven-x-halt-req %b", hr_u);
    if (th_f === 1'b0 && hr_f === 1'b0 && s_f === 3'b000) $display("PASS chain-driven-pins-stay-known"); else $display("FAIL chain-driven-pins-stay-known %b %b %b", th_f, hr_f, s_f);
    $finish;
  end
endmodule
