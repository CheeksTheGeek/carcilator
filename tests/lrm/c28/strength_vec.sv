`define CHK(id, c) if (c) $display("PASS %s", id); else $display("FAIL %s", id);
module t;
  wire [1:0] vecx;
  assign (strong1, weak0) vecx = 2'b10;   // bit1 strong1, bit0 weak0
  assign (weak1, strong0) vecx = 2'b01;   // bit1 strong0?? no: bit1 = 0 weak... see below
  initial begin
    #1;
    // bit1: strong1 (from first) vs weak0... second drives bit1 = 0 with strong0 -> strong0 vs strong1 conflict -> x
    // bit0: weak0 (first) vs weak1 (second) -> x
    `CHK("28.12.vector-unequal-strength-driver-pair", vecx === 2'bxx)
    $finish;
  end
endmodule
