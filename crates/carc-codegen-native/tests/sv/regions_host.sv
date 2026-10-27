// Host-driven clock: the assertion's sampled values come from the Preponed region.
module dut(input clk);
  int cyc = 0;
  reg [15:0] crc = 16'h5aef;
  wire a = crc[0];
  wire b = crc[4];
  int fails = 0;
  assert property (@(posedge clk) a [-> 2] |-> b)
  else fails <= fails + 1;
  always @(posedge clk) begin
    cyc <= cyc + 1;
    crc <= {crc[14:0], crc[15] ^ crc[2] ^ crc[0]};
    if (cyc == 15) $display("fails=%0d", fails);
  end
endmodule
