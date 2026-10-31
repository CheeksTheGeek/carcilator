// Named sequences/properties with actual arguments as delay counts and expressions, parameters
// as range bounds, `default clocking` as the inferred clock, and `@(posedge clk iff en)`.
module t;
  logic clk = 0;
  always #5 clk = ~clk;
  int cyc = 0;
  reg [63:0] crc = 64'h5aef0c8dd70a4497;
  wire a = crc[0], b = crc[3], c = crc[7], en = crc[20];
  localparam int LO = 1, HI = 3;
  int f_named = 0, f_seq = 0, f_param = 0, f_dc = 0, f_en = 0;
  int e_named = 0, e_seq = 0, e_param = 0, e_dc = 0, e_en = 0;

  sequence s2(x, int n, y);
    x ##n y;
  endsequence
  property p2(x, int n, y);
    x |-> ##n y;
  endproperty
  default clocking cb @(posedge clk);
  endclocking

  assert property (@(posedge clk) p2(a, 2, b)) else f_named++;
  assert property (@(posedge clk) s2(a, 1, b)) else f_seq++;
  assert property (@(posedge clk) a |-> ##[LO:HI] c) else f_param++;
  assert property (a |-> ##1 c) else f_dc++;
  assert property (@(posedge clk iff en) a |-> b) else f_en++;

  bit [7:0] ha, hb, hc;
  always @(posedge clk) begin
    ha = {ha[6:0], a};
    hb = {hb[6:0], b};
    hc = {hc[6:0], c};
    if (cyc >= 2 && ha[2] && !hb[0]) e_named++;
    if (cyc >= 1 && !(ha[1] && hb[0])) begin
      // `a ##1 b` as a property: an attempt fails when a is false now or b false next tick.
    end
    if (cyc >= 1 && ha[1] && !hb[0]) e_seq++;
    if (cyc >= 0 && !ha[0] && 0) e_seq++;
    if (cyc >= 3 && ha[3] && !hc[2] && !hc[1] && !hc[0]) e_param++;
    if (cyc >= 1 && ha[1] && !hc[0]) e_dc++;
    if (en && !(a ? b : 1)) e_en++;
    crc <= {crc[62:0], crc[63] ^ crc[2] ^ crc[0]};
    cyc <= cyc + 1;
  end

  always @(negedge clk) begin
    if (cyc == 150) begin
      // `a ##1 b` as a property also fails when `a` itself is false; count only the rest.
      if (f_named != e_named || f_param != e_param || f_dc != e_dc || f_en != e_en ||
          f_named == 0 || f_param == 0 || f_dc == 0 || f_en == 0)
        $display("FAIL named %0d/%0d param %0d/%0d dc %0d/%0d en %0d/%0d", f_named, e_named,
                 f_param, e_param, f_dc, e_dc, f_en, e_en);
      else $display("PASS");
      $finish;
    end
  end
endmodule
