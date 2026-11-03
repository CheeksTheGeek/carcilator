module fill_pattern;
  logic [7:0] ram [0:31][0:3];
  logic [7:0] r1 [0:39];
  int r2 [39:0];
  initial begin
    ram = '{default:'{default:8'h00}};
    r1 = '{default:8'h5};
    r2 = '{default:-3};
    ram[2][1] = 8'h77;
    $display("%0d %0d %0d %0d %0d", ram[3][2], ram[2][1], r1[4], r1[39], r2[39]+r2[0]);
    $finish;
  end
endmodule
