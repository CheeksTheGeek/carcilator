// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
// Part-selects of an element of a packed array, partly outside the element, written by an `initial` block (the
// event-driven emitter, not a static unit): the bits inside the element are written, the neighbours are not
// touched (LRM 11.5.1). Self-checking: prints "psel_elem_initial: N pass 0 fail".
module psel_elem_initial;
  reg [3:0][49:0] pa, pr;
  reg [2:0][99:0] pb, pbr;
  localparam [15:0] V = 16'hbeef;
  integer pass_n = 0, fail_n = 0, ix, e, k;
  task automatic chk(input bit ok, input string nm); begin
    if (ok) pass_n = pass_n + 1; else begin fail_n = fail_n + 1; $display("FAIL %s", nm); end end endtask
  initial begin
    pa = {4{50'h25c3a5c3a5c3a}}; pr = pa;
    // top, constant index: bits 42..49 of element 2 are written, 50..57 (element 3) are not
    pa[2][42 +: 16] = V;
    for (k = 0; k < 8; k = k + 1) pr[2][42 + k] = V[k];
    chk(pa === pr, "top const");
    // bottom, variable index
    ix = -5; e = 1;
    pa[e][ix +: 16] = V;
    for (k = 5; k < 16; k = k + 1) pr[1][ix + k] = V[k];
    chk(pa === pr, "bottom var");
    // minus form, non-blocking
    ix = 55; e = 3;
    pa[e][ix -: 16] <= V;
    for (k = 0; k < 16; k = k + 1) if (ix - 15 + k < 50) pr[3][ix - 15 + k] = V[k];
    #1 chk(pa === pr, "top minus nba");
    pb = {3{100'hfedcba9876543210fedcba987}}; pbr = pb;
    ix = 92; e = 1;
    pb[e][ix +: 16] = V;
    for (k = 0; k < 8; k = k + 1) pbr[1][ix + k] = V[k];
    chk(pb === pbr, "100-bit top var");
    $display("psel_elem_initial: %0d pass %0d fail", pass_n, fail_n);
    $finish;
  end
endmodule
