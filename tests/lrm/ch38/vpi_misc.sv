module t;
  logic [7:0] mem [0:3];
  logic [7:0] m2 [0:1][0:2];
  logic [7:0] pad = 8'h00;
  initial begin
    mem[0] = 8'h10; mem[1] = 8'h11; mem[2] = 8'h12; mem[3] = 8'h13;
    m2[0][0] = 8'h20; m2[0][1] = 8'h21; m2[0][2] = 8'h22; m2[1][0] = 8'h30; m2[1][1] = 8'h31; m2[1][2] = 8'h32;
    #10 $finish;
  end
endmodule
