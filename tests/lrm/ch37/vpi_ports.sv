module child (input logic [3:0] a, output logic [3:0] y, input logic en, inout wire io);
  assign y = en ? ~a : a;
endmodule
module mid (input logic [3:0] mi, output logic [3:0] mo);
  child c (.a(mi), .y(mo), .en(1'b1), .io());
endmodule
module t;
  logic [3:0] w = 4'h3;
  wire [3:0] q;
  logic [3:0] n;
  child u (.a(w), .y(q), .en(w[0]), .io());
  mid m (.mi(w), .mo(n));
  initial #10 $finish;
endmodule
