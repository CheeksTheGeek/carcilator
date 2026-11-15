// lane v9-calperf2: slices stored by a process that suspends (an `always @(negedge clk)`, the event kernel) into a 3 000-bit four-state
// register that clocked logic also reads and writes: a constant member, a member at a variable offset, a member past the end (dropped,
// LRM 11.5.1), a slice of X and of Z, a partial-width member; an `always @(wb)` process watches the register. The slices are put into the
// planes in place (`qput_wide_pl`), no `BitVec` of the whole register is built per store.
module top;
  logic clk = 0;
  logic [2999:0] wb;
  logic [63:0] acc;
  logic [2:0] sel;
  integer n = 0, i, wakes = 0;
  always #5 clk = ~clk;
  initial begin
    wb = 'x;
    for (i = 0; i < 3000; i += 32) wb[i +: 32] = 32'h6a09e667 * (i + 3);
    sel = 0;
  end
  always_ff @(posedge clk) begin
    acc <= wb[sel * 100 +: 64] ^ {acc[62:0], acc[63]};
    n <= n + 1;
  end
  always @(posedge clk) wb[2900 +: 8] <= n[7:0] ^ 8'h5a;     // a clocked writer too: the waiters of `wb` are told from a copy (`np`)
  always @(wb) wakes = wakes + 1;
  always @(negedge clk) begin
    wb[7 +: 40] = {n[7:0], 32'h12345678};                  // constant offset
    wb[sel * 400 + 1 +: 24] = 24'(n * 77);                  // variable offset
    wb[2990 +: 24] = 24'hABCDEF;                            // runs past the end: the bits past it are dropped
    if (n == 3) wb[1000 +: 16] = 16'bx1z0x1z0x1z0x1z0;
    if (n == 5) wb[2000 +: 70] = {70{1'bz}};
    if (n == 7) wb[1000 +: 16] = 16'h0f0f;                  // the unknown bits go again
    if (n == 8) wb[2000 +: 70] = 70'h3fffffffffffffffff;
    $display("%0d %0d %h %h %b", n, wakes, acc, wb[sel * 400 +: 64], wb[1000 +: 16]);
    $display("%h", wb[2900 +: 100]);
    sel = sel + 3'd1;
    if (n == 14) $finish;
  end
endmodule
