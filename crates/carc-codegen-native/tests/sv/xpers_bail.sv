// lane v8-xpers: a cluster whose fast branch always bails (the index {1'b1, sel} of a 16-entry array is out of range: the read is X, LRM 7.4.6)
// must not wake the readers of the outputs that did not change. `p` changes once in 16 cycles; its readers `q` and `t` follow it.
module top;
  logic clk = 0;
  logic [3:0] sel = 0;
  logic [7:0] a = 0;
  logic [7:0] arr [0:15];
  logic [7:0] o, p, q, t, r;
  initial for (int i = 0; i < 16; i++) arr[i] = 8'(i);
  always_comb o = arr[{1'b1, sel}];
  always_comb p = a + 8'd1;
  always_comb q = p ^ 8'h55;
  always_comb t = ~p;
  always_comb r = o ^ q ^ t;
  always #5 clk = ~clk;
  always @(posedge clk) begin
    sel <= sel + 4'd1;
    if (sel == 4'd15) a <= a + 8'd1;
  end
  initial begin
    #1000;
    $display("q=%h t=%h p=%h o=%b r=%b", q, t, p, o, r);
    $finish;
  end
endmodule
