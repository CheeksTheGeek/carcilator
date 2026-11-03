// Units with acyclic control flow: a case with a default, an if/else-if chain, nested ifs that write
// different registers on different paths, in a combinational block and in clocked ones.
module t;
  reg clk = 0;
  reg [31:0] lfsr = 32'hace1;
  reg [3:0] sel = 0;
  reg [31:0] a = 0, b = 0, c = 0, d = 0, sum = 0;
  reg [31:0] y;
  reg [7:0] z;
  integer cyc = 0;
  always #5 clk = ~clk;
  always @* begin
    case (sel)
      4'd0: y = a + 1;
      4'd1, 4'd2: y = b ^ a;
      4'd3: begin y = c; if (a[0]) y = y + 7; end
      default: y = d - 3;
    endcase
    if (y[3:0] == 4'd5) z = 8'h11;
    else if (y[3:0] == 4'd6) z = 8'h22;
    else if (y[7]) z = 8'h33;
    else z = y[7:0];
  end
  always @(posedge clk) begin
    lfsr <= {lfsr[30:0], lfsr[31] ^ lfsr[21] ^ lfsr[1] ^ lfsr[0]};
    sel <= lfsr[3:0];
    cyc <= cyc + 1;
    if (lfsr[4]) begin
      if (lfsr[5]) a <= a + y;
      else b <= b + z;
    end else if (lfsr[6]) begin
      c <= c ^ y;
    end else begin
      d <= d + {24'd0, z};
      if (lfsr[7]) a <= 0;
    end
    sum <= sum * 31 + a + b + c + d;
    if (cyc == 200) begin
      $display("sum=%h y=%h z=%h", sum, y, z);
      $finish;
    end
  end
endmodule
