// LRM 10.11: net aliases are transitive and symmetric; drivers of any alias name drive all of them; aliases inside a
// child instance are seen through hierarchical names; one alias statement may name several nets.
module sub;
  wire [7:0] p, q;
  logic [7:0] src;
  alias p = q;
  assign p = src;
endmodule

module t;
  wire [7:0] a, b, c, d, e;
  wire [7:0] x, y;
  logic [7:0] da, dhi, dlo;
  sub s ();
  alias a = b;
  alias b = c;
  alias d = e = a;
  assign a = da;
  assign x[3:0] = dlo[3:0];
  assign y[7:4] = dhi[7:4];
  alias x = y;
  initial begin
    da = 8'h3C; dlo = 8'h0A; dhi = 8'hB0; s.src = 8'h77;
    #1;
    if (c === 8'h3C && b === 8'h3C) $display("PASS 10.11-transitive"); else $display("FAIL 10.11-transitive b=%h c=%h", b, c);
    if (d === 8'h3C && e === 8'h3C) $display("PASS 10.11-multi-net-statement"); else $display("FAIL 10.11-multi-net-statement d=%h e=%h", d, e);
    if (x === 8'hBA && y === 8'hBA) $display("PASS 10.11-drivers-merge"); else $display("FAIL 10.11-drivers-merge x=%h y=%h", x, y);
    if (s.p === 8'h77 && s.q === 8'h77) $display("PASS 10.11-instance-alias"); else $display("FAIL 10.11-instance-alias p=%h q=%h", s.p, s.q);
    da = 8'h55; #1;
    if (e === 8'h55) $display("PASS 10.11-follows"); else $display("FAIL 10.11-follows e=%h", e);
    $finish;
  end
endmodule
