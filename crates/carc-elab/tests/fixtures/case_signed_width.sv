// A case compares subject and items at their common width; a signed operand is sign-extended
// only when every operand is signed.
module t;
  wire signed [1:0] sb11 = 2'sb11;
  initial begin
    case (sb11) 4'b1111: $display("A1"); default: $display("B1"); endcase
    case (sb11) 4'sb1111: $display("A2"); default: $display("B2"); endcase
    case (4'b1111) sb11: $display("A3"); default: $display("B3"); endcase
    case (4'b0011) sb11: $display("A4"); default: $display("B4"); endcase
    $finish;
  end
endmodule
