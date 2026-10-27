// {a, b} = v in clocked static code, blocking and non-blocking, with part selects and arrays.
module concat_lvalue;
  logic clk = 0;
  always #5 clk = ~clk;
  bit [7:0] cnt;
  bit [3:0] a, b;
  bit [4:0] c;
  bit [11:0] r;
  bit [5:0] rb;
  bit [2:0] m [0:3];
  bit [20:0] wide;
  bit [3:0] wb;
  bit [20:0] tot;
  always @(posedge clk) begin
    cnt <= cnt + 7;
    {a, b} <= cnt;
    {c, r[5:2], m[cnt[1:0]]} <= {cnt, cnt[3:0], 4'd0} ^ 21'h15a5a5;
    {rb, wb} = {cnt, 2'b01};
    tot <= {a, b, c, rb, m[0], m[1], m[2]} ^ {13'd0, cnt};
    wide[20:5] <= {cnt, cnt};
    $display("%0d a=%h b=%h c=%h r=%h rb=%h m=%b%b%b%b wide=%h wb=%h tot=%h", cnt, a, b, c, r, rb, m[0], m[1], m[2], m[3], wide, wb, tot);
    if (cnt > 100) $finish;
  end
endmodule
