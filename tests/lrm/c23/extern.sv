`define CHK(id, c) if (c) $display("PASS %s", id); else $display("FAIL %s", id);
extern module em #(parameter int P = 1) (input logic [P-1:0] a, output logic [P-1:0] b);
module em #(parameter int P = 1) (input logic [P-1:0] a, output logic [P-1:0] b);
  assign b = ~a;
endmodule
extern module em2 (input int x, output int y);
module em2 (.*); assign y = x + 1; endmodule
module t;
  logic [3:0] a = 4'h3, b; int y;
  em #(.P(4)) u (.a(a), .b(b));
  em2 u2 (.x(5), .y(y));
  initial begin #1;
    `CHK("23.5.extern-module-decl", b == 4'hc)
    `CHK("23.5.extern-dotstar-port-decl", y == 6)
    $finish;
  end
endmodule
