// pullup, and a weaker-than-strong driver overriding it per bit.
module driver (
    output wire b0,
    output wire b1,
    output wire b2,
    output wire b3
);
  reg [3:0] v = 4'b1010;
  buf (strong0, pull1) u_buf0 (b0, v[0]);
  buf (strong0, pull1) u_buf1 (b1, v[1]);
  not (strong0, pull1) u_not2 (b2, v[2]);
  not (strong0, pull1) u_not3 (b3, v[3]);
endmodule

module t;
  wire [3:0] bus;
  pullup u_pu0 (bus[0]);
  pullup u_pu1 (bus[1]);
  pullup u_pu2 (bus[2]);
  pullup u_pu3 (bus[3]);
  driver u_driver (bus[0], bus[1], bus[2], bus[3]);
  initial begin
    #1 $display("bus=%b", bus);
    $finish;
  end
endmodule
