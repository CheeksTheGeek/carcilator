module dlatch #(parameter W=1) (input clk_i, input [W-1:0] data_i, output logic [W-1:0] data_o);
  logic [W-1:0] data_r;
  always_latch begin
    if (clk_i) data_r <= data_i;
  end
  assign data_o = data_r;
endmodule

// negedge-domain consumer fed through a negedge latch, as in bp_core_lite
module core(input clk_i, input v_i, output logic seen_r, output logic [3:0] cnt_r);
  wire negedge_clk = ~clk_i;
  logic lv;
  dlatch #(1) nl(.clk_i(negedge_clk), .data_i(v_i), .data_o(lv));
  always_ff @(posedge negedge_clk) begin
    seen_r <= lv;
    if (lv) cnt_r <= cnt_r + 1;
  end
endmodule

module top;
  bit clk = 0;
  always #5 clk = ~clk;
  logic v_r = 0, seen_r;
  logic [3:0] cnt_r;  // driven by the output port: a declaration initializer would mix procedural and continuous drivers (LRM 6.5, 10.5)
  integer n = 0;
  always_ff @(posedge clk) begin
    n <= n + 1;
    v_r <= (n == 3) || (n == 4) || (n == 9);
  end
  core c(.clk_i(clk), .v_i(v_r), .seen_r(seen_r), .cnt_r(cnt_r));
  always @(negedge clk) $display("%0t n=%0d v=%b seen=%b cnt=%0d", $time, n, v_r, seen_r, cnt_r);
  initial begin #200 $finish; end
endmodule
