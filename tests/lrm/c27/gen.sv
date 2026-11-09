`define CHK(id, c) if (c) $display("PASS %s", id); else $display("FAIL %s", id);
module leaf #(parameter int ID = 0) (output int o); assign o = ID; endmodule
module genm #(parameter int N = 4, parameter bit USE_A = 1, parameter int MODE = 2) ();
  // 27.4 loop generate
  genvar i;
  logic [N-1:0] vec;
  generate
    for (i = 0; i < N; i = i + 1) begin : gl
      localparam int SQ = i * i;
      assign vec[i] = (i % 2);
      int local_v = SQ;
    end
  endgenerate
  // loop with named block, nested
  for (genvar a = 0; a < 2; a++) begin : outer
    for (genvar b = 0; b < 3; b++) begin : inner
      localparam int P = a * 10 + b;
    end
  end
  // loop with non-unit step, descending
  for (genvar k = 6; k > 0; k -= 2) begin : desc
    localparam int KV = k;
  end
  // 27.5 conditional generate
  if (USE_A) begin : cond_a
    localparam int WHO = 1;
  end else begin : cond_a   // same name in else branch is allowed (only one elaborates)
    localparam int WHO = 2;
  end
  case (MODE)
    1: begin : cs localparam int V = 100; end
    2: begin : cs localparam int V = 200; end
    default: begin : cs localparam int V = 300; end
  endcase
  // unnamed generate block, 27.6 external names genblk<n>
  if (N > 2) begin
    localparam int UN = 7; initial begin if ($sformatf("%m") == "t.g.genblk6") $display("PASS 27.6.percent-m-unnamed-block"); else $display("FAIL 27.6.percent-m-unnamed-block"); end
  end
  // generate with instances
  for (genvar j = 0; j < 3; j++) begin : insts
    int r;
    leaf #(.ID(j + 1)) u (.o(r));
  end
  // generate const function
  function automatic int cf(int x); return x + 1; endfunction
  for (genvar q = 0; q < cf(1); q++) begin : fn_loop
    localparam int QQ = q;
  end
  // implicit generate-if without begin-end
  if (N == 4) localparam int FOUR = 4;
  // generate region keyword optional + nested if/for
  for (genvar u = 0; u < 2; u++) begin : nest
    if (u == 0) begin : zero localparam int Z = 0; end
    else begin : one localparam int Z = 1; end
  end
endmodule
module t;
  genm #(.N(4)) g();
  genm #(.N(2), .USE_A(0), .MODE(5)) g2();
  initial begin
    #1;
    `CHK("27.4.genloop-localparam", g.gl[3].SQ == 9)
    `CHK("27.4.genloop-per-iter-var", g.gl[2].local_v == 4)
    `CHK("27.4.genloop-assign", g.vec == 4'b1010)
    `CHK("27.4.nested-loops", g.outer[1].inner[2].P == 12)
    `CHK("27.4.nonunit-step", g.desc[4].KV == 4 && g.desc[2].KV == 2)
    `CHK("27.5.if-generate", g.cond_a.WHO == 1)
    `CHK("27.5.if-generate-else", g2.cond_a.WHO == 2)
    `CHK("27.5.case-generate", g.cs.V == 200 && g2.cs.V == 300)
    `CHK("27.6.unnamed-block-hier-ref", g.genblk6.UN == 7)
    `CHK("27.4.insts-in-loop", g.insts[0].r == 1 && g.insts[2].r == 3)
    `CHK("27.4.loop-bound-const-func", g.fn_loop[1].QQ == 1)
    `CHK("27.5.nested-if-in-loop", g.nest[0].zero.Z == 0 && g.nest[1].one.Z == 1)
    $finish;
  end
endmodule
