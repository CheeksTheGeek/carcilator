// unique casez with wildcard items (four-state path): overlap check builds and reports
module top;
  reg [1:0] value;
  initial begin
    value = 2'b00;
    unique casez (value) 2'b00: ; 2'b01: ; 2'b1?: ; endcase
    value = 2'b11;
    unique casez (value) 2'b00: ; 2'b01: ; 2'b1?: ; endcase
    value = 2'b10;
    unique casez (value) 2'b1?: ; 2'b?0: ; 2'b01: ; endcase   // overlap at 2'b10
    $display("done");
    $finish;
  end
endmodule
