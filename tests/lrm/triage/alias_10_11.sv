// LRM 10.11 net aliasing: "alias a = b;" makes a and b the same net; a change on either is seen on both.
module t;
  wire [7:0] a, b;
  alias a = b;
  logic [7:0] drv;
  assign a = drv;
  initial begin
    drv = 8'h5A; #1;
    if (b === 8'h5A) $display("PASS 10.11-alias-same-net"); else $display("FAIL 10.11-alias-same-net b=%h", b);
    drv = 8'hC3; #1;
    if (b === 8'hC3) $display("PASS 10.11-alias-follows"); else $display("FAIL 10.11-alias-follows b=%h", b);
    $finish;
  end
endmodule
