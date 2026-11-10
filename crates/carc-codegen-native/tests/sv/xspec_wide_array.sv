// Arrays of four-state elements wider than 64 bits (flat two-plane fields): a transposed copy
// driven bit by bit (`assign rev[j][i] = in[i][j]`, as XuanTie's CLIC arbiter), an array of wide
// nets driven by element, a wide variable array a static clocked unit writes by element and by bit,
// with X and Z driven on some bits (LRM 6.5: an undriven net bit is Z; LRM 7.4.6: unwritten
// elements of a variable are X).
module tb;
  reg clk = 0;
  reg [7:0] cnt = 8'h01;
  wire [79:0] in [0:3];
  wire [3:0] rev [0:79];
  wire [79:0] el [0:2];
  reg [79:0] mem [0:3];
  reg [79:0] r1, r2, r3, r4;
  reg [3:0] r5;
  genvar i, j;
  generate
    for (i = 0; i < 4; i = i + 1) begin : gi
      assign in[i] = {cnt, cnt, 8'(i), 8'hf0, cnt[3:0], 4'(i), 8'hc3, 16'h0, cnt} ^ {10{cnt}};
    end
    for (j = 0; j < 80; j = j + 1) begin : gj
      for (i = 0; i < 4; i = i + 1) begin : gk
        assign rev[j][i] = in[i][j];
      end
    end
  endgenerate
  assign el[0] = {80{cnt[0]}};
  reg [79:0] ux;
  assign el[1] = ux ^ {10{cnt}};
  // el[2] is never driven: Z
  always #5 clk = ~clk;
  always @(posedge clk) begin
    cnt <= cnt + 8'd3;
    mem[cnt[1:0]] <= in[cnt[1:0]];
    r1 <= in[1] + el[0];
    r2 <= el[1] | el[2];
    r3 <= mem[1];
    r4 <= {rev[3], rev[2], rev[70], rev[1], rev[0], rev[79], rev[5], rev[6], rev[7], rev[8],
           rev[9], rev[10], rev[11], rev[12], rev[13], rev[14], rev[15], rev[16], rev[17], rev[18]};
    r5 <= rev[cnt[2:0]];
  end
  initial begin
    repeat (8) begin
      #10 $display("t=%0t r1=%h r2=%b r3=%h r4=%h r5=%b", $time, r1, r2, r3, r4, r5);
    end
    $finish;
  end
endmodule
