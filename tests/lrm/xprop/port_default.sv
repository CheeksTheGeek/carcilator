// 23.2.2.4: an omitted input uses its default value; an explicit empty `.e()` leaves the port unconnected (z), default unused.
module dflt_child (input logic [1:0] e = 2'b10, output logic ok_default, output logic ok_open);
  logic [1:0] t; assign t = e;
  assign ok_default = (t === 2'b10);
  assign ok_open = (t === 2'bzz);
endmodule

module xprop_port_default;
  logic od1, oo1, od2, oo2;
  dflt_child dc_omitted (.ok_default(od1), .ok_open(oo1));
  dflt_child dc_open (.e(), .ok_default(od2), .ok_open(oo2));
  initial begin #1;
    if (od1 === 1'b1) $display("PASS port-default-used-when-omitted"); else $display("FAIL port-default-used-when-omitted");
    if (oo2 === 1'b1) $display("PASS port-default-unused-when-open"); else $display("FAIL port-default-unused-when-open");
  end
endmodule
