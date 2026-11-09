// LRM 10.6.1 / 10.6.2: force and procedural assign keep following their expression until released; release of a variable
// keeps the value, of a net re-evaluates its drivers; a later force supersedes an earlier one; part-select forces follow.
module t;
  reg [3:0] a, b;
  reg [7:0] v, p, q;
  reg [3:0] av;
  wire [3:0] w;
  reg [3:0] drv;
  assign w = drv;
  initial begin
    a = 4'h3; b = 4'h5; drv = 4'h9; v = 8'h00; p = 8'h00; q = 8'h00; av = 4'h0;
    #1;
    force w = a;
    #1;
    if (w === 4'h3) $display("PASS 10.6.2-net-force"); else $display("FAIL 10.6.2-net-force w=%h", w);
    a = 4'h4; #1;
    if (w === 4'h4) $display("PASS 10.6.2-net-follows"); else $display("FAIL 10.6.2-net-follows w=%h", w);
    force w = b; #1; a = 4'h7; #1;
    if (w === 4'h5) $display("PASS 10.6.2-later-force-supersedes"); else $display("FAIL 10.6.2-later-force-supersedes w=%h", w);
    release w; #1;
    if (w === 4'h9) $display("PASS 10.6.2-net-release-redrives"); else $display("FAIL 10.6.2-net-release-redrives w=%h", w);
    drv = 4'hA; #1;
    if (w === 4'hA) $display("PASS 10.6.2-net-follows-driver-again"); else $display("FAIL 10.6.2-net-follows-driver-again w=%h", w);

    force v[3:0] = a; #1;
    a = 4'h1; #1;
    if (v === 8'h01) $display("PASS 10.6.2-part-select-follows"); else $display("FAIL 10.6.2-part-select-follows v=%h", v);
    release v[3:0]; #1;
    a = 4'h2; #1;
    if (v === 8'h01) $display("PASS 10.6.2-variable-release-keeps"); else $display("FAIL 10.6.2-variable-release-keeps v=%h", v);
    v = 8'h77; #1;
    if (v === 8'h77) $display("PASS 10.6.2-write-after-release"); else $display("FAIL 10.6.2-write-after-release v=%h", v);

    assign av = a; #1;
    a = 4'h6; #1;
    if (av === 4'h6) $display("PASS 10.6.1-assign-follows"); else $display("FAIL 10.6.1-assign-follows av=%h", av);
    deassign av; #1;
    a = 4'h8; #1;
    if (av === 4'h6) $display("PASS 10.6.1-deassign-keeps"); else $display("FAIL 10.6.1-deassign-keeps av=%h", av);

    assign p = {4'h0, a}; #1;
    force p = 8'hEE; #1;
    a = 4'hB; #1;
    if (p === 8'hEE) $display("PASS 10.6.2-force-over-assign"); else $display("FAIL 10.6.2-force-over-assign p=%h", p);
    release p; #1;
    if (p === 8'h0B) $display("PASS 10.6.2-release-restores-assign"); else $display("FAIL 10.6.2-release-restores-assign p=%h", p);
    $finish;
  end
endmodule
