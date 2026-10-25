// Case items keep X/Z (V3Unknown.cpp:190-196): an out-of-range select item is X, wildcard bits
// survive inside ?: arms, and `unique case` with a default never reports "no match".
module t;
  logic [6:0] data = 7'h55;
  logic [2:0] index;
  logic m0, m1, mx, mz, mp, mxw, mzw, r;
  initial begin
    for (int j = 0; j < 8; j++) begin
      index = 3'(j);
      case (1'b0) data[index]: m0 = 1; default: m0 = 0; endcase
      case (1'b1) data[index]: m1 = 1; default: m1 = 0; endcase
      casex (1'b1) data[index]: mx = 1; default: mx = 0; endcase
      casez (1'b1) data[index]: mz = 1; default: mz = 0; endcase
      case (2'b10) (index == 7 ? 2'b?0 : index == 0 ? 2'bx0 : data[1:0]): mp = 1; default: mp = 0; endcase
      casex (2'b10) (index == 7 ? 2'b?0 : index == 0 ? 2'bx0 : data[1:0]): mxw = 1; default: mxw = 0; endcase
      casez (2'b10) (index == 7 ? 2'b?0 : index == 0 ? 2'bx0 : data[1:0]): mzw = 1; default: mzw = 0; endcase
      unique case (1'b1) data[0]: r = 1; default: r = 0; endcase
      $display("%0d %b%b%b%b %b%b%b %b", j, m0, m1, mx, mz, mp, mxw, mzw, r);
    end
    $finish;
  end
endmodule
