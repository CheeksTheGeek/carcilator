// bufif/notif/nmos/pmos driving a shared bus, pullup, strengths.
module t;
  reg [3:0] d;
  reg [3:0] en;
  tri [3:0] bus;
  wire w1;
  wire pu;
  bufif1 g0 (bus[0], d[0], en[0]);
  bufif0 g1 (bus[1], d[1], en[1]);
  notif1 g2 (bus[2], d[2], en[2]);
  notif0 g3 (bus[3], d[3], en[3]);
  pullup (pu);
  nmos n1 (w1, d[0], en[0]);
  initial begin
    d = 4'b1010; en = 4'b0101;
    #1 $display("bus=%b w1=%b pu=%b", bus, w1, pu);
    en = 4'b1111;
    #1 $display("bus=%b w1=%b", bus, w1);
    en = 4'b0000;
    #1 $display("bus=%b w1=%b", bus, w1);
    d = 4'b0101; en = 4'b1010;
    #1 $display("bus=%b w1=%b", bus, w1);
    $finish;
  end
endmodule
