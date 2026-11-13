// v9-xfree: which four-state variables are X-free by structure (`carc_schedule::xfree`): a known declaration initialiser and
// stores of X-free values only. Names starting `ok_` are proven, names starting `no_` are not.
module tb;
  reg clk = 0;
  always #1 clk = ~clk;
  reg [7:0] u;                    // never written: X
  reg [7:0] w = 8'd5;
  reg ok_a = 0;
  reg [7:0] ok_cnt = 0;
  reg [7:0] ok_sum = 1;           // reads only proven cells
  reg ok_eq = 0;                  // === is known for any operands
  reg [7:0] ok_mux = 0;
  reg no_nodef;                   // no initialiser: starts X
  reg no_u = 0;                   // stores an X cell
  reg [7:0] no_div = 0;           // division by a variable: X when it is zero
  reg [7:0] no_sel = 0;           // select that can leave its operand
  reg [7:0] no_chain = 0;         // reads a cell that is not proven
  reg [7:0] no_part = 0;          // part store keeps the other bits: not whole
  always @(posedge clk) begin
    ok_a <= ~ok_a;
    ok_cnt <= ok_cnt + 8'd1;
    ok_sum <= ok_cnt + w;
    ok_eq <= (u === 8'bx);
    ok_mux <= ok_a ? ok_cnt : w;
    no_nodef <= ~no_nodef;
    no_u <= u[0];
    no_div <= ok_cnt / u;
    no_sel <= ok_cnt[u[2:0]];
    no_chain <= no_div + 8'd1;
    no_part[3:0] <= ok_cnt[3:0];
  end
  initial begin
    #40;
    $display("done %0d %0d %b %b %b %0d", ok_cnt, ok_sum, ok_a, ok_eq, ok_mux, w);
    $display("%b %b %0d %0d %0d %0d", no_nodef, no_u, no_div, no_sel, no_chain, no_part);
    $finish;
  end
endmodule
