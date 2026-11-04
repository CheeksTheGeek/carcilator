// A parameter array of wide packed structs read with a run-time index (kmac AppCfg shape).
package p;
  typedef struct packed {
    logic [1:0]   Mode;
    logic         PrefixMode;
    logic [351:0] Prefix;
    logic [2:0]   Strength;
  } cfg_t;
  localparam cfg_t C0 = '{Mode: 2'd1, PrefixMode: 1'b0, Prefix: 352'h1234, Strength: 3'd2};
  localparam cfg_t C1 = '{Mode: 2'd2, PrefixMode: 1'b1, Prefix: {11{32'hcafe0001}}, Strength: 3'd5};
  localparam cfg_t C2 = '{Mode: 2'd3, PrefixMode: 1'b1, Prefix: {352{1'b1}}, Strength: 3'd7};
endpackage

module t;
  import p::*;
  logic clk = 0;
  always #5 clk = ~clk;
  parameter cfg_t Cfg [3] = '{C0, C1, C2};
  bit [1:0] sel;
  bit [1:0] mode;
  bit [2:0] strength;
  bit [351:0] prefix;
  bit pmode;
  int n = 0;
  always_comb begin
    mode = Cfg[sel].Mode;
    strength = Cfg[sel].Strength;
    pmode = Cfg[sel].PrefixMode;
    prefix = Cfg[sel].Prefix;
  end
  bit [2:0] st_q;
  always @(posedge clk) begin
    n <= n + 1;
    sel <= 2'(n % 4);
    st_q <= Cfg[sel].Strength;
    $display("%0d %0d %0d %0d %h %0d", n, sel, mode, strength, prefix, st_q);
    if (n == 20) $finish;
  end
endmodule
