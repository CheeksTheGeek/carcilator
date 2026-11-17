// A struct bus whose payload field is X in some cycles while its header field is read (lane v9-xfgate2): every bit of `bus` is
// written (the header and the payload by separate blocks), so no bit stays X for the whole run, and the readers see the payload
// only in `rp`. The header reader's field-grain guard (few units read the bus in part) must test the unknown plane over the
// header bits; the payload reader must still see the X.
module tb;
  typedef struct packed {
    logic [7:0] hdr;
    logic [23:0] payload;
  } bus_t;
  reg clk = 0;
  always #5 clk = ~clk;
  integer n = 0;
  bus_t bus;
  logic [15:0] rh, rp, rt;
  always_comb rh = bus.hdr + 16'd1;
  always_comb rp = bus.payload[3:0] ^ 4'h5;
  always_comb rt = bus.hdr[3:0] ^ 4'ha;
  always @(posedge clk) begin
    n <= n + 1;
    bus.hdr <= n[7:0] * 8'd3;
  end
  always @(posedge clk) bus.payload <= (n % 3 == 1) ? 24'bx : {n[7:0], 16'h1234} + n[23:0];
  always @(negedge clk) begin
    $display("%0d rh=%h rp=%b rt=%h", n, rh, rp, rt);
    if (n == 40) $finish;
  end
endmodule
