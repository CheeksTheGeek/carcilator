module t;
  int cnt;
  function automatic int c(int v); ++cnt; return v; endfunction
  wire signed [1:0] sb = 2'sb11;
  initial begin
    case (sb) 4'b1111: $display("A"); c(1): $display("C"); default: $display("B"); endcase
    case (sb) 4'sb1111: $display("A2"); c(1): $display("C"); default: $display("B2"); endcase
    $finish;
  end
endmodule
