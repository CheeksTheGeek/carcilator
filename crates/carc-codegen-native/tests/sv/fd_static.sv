// $fwrite / $fdisplay to a descriptor in clocked static code.
module fd_static;
  logic clk = 0;
  always #5 clk = ~clk;
  integer fd = 1;
  bit [7:0] cnt;
  always @(posedge clk) begin
    cnt <= cnt + 3;
    $fwrite(fd, "w%0d ", cnt);
    $fdisplay(fd, "d=%h", cnt);
    $fflush;
    $fflush(fd);
    if (cnt > 30) $finish;
  end
endmodule
