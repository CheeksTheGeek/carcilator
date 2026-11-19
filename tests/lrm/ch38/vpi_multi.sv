module child (input logic [3:0] a, output logic [3:0] y, input logic en);
  assign y = en ? ~a : a;
endmodule
module t;
  logic [3:0] w = 4'h3;
  wire [3:0] q;
  logic [3:0] n;
  child u (.a(w), .y(q), .en(1'b1));
  child m (.a(q), .y(n), .en(1'b1));
  initial #10 $finish;
endmodule
