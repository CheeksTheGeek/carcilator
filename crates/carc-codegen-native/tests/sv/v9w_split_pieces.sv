// v9-widet reducer for the EH1 hiperf libc cost (31 % of its instructions): a 4096-bit four-state net that 2048 comb
// assigns write in 2-bit pieces. Every cluster that writes some pieces used to copy the whole 512-byte value plane at its
// entry (libc memcpy) and compare it whole at its end (libc bcmp); only the bytes it writes can differ.
module tb;
  reg clk = 0;
  always #1 clk = ~clk;
  reg [7:0] u;                      // never written: keeps the design four-state
  reg ux = 0;
  reg [31:0] cnt = 0;
  reg [2047:0] src = 2048'h1;
  wire [4095:0] big;
  genvar g;
  generate
    for (g = 0; g < 2048; g = g + 1) begin : G
      assign big[2*g +: 2] = src[g] ? {src[(g + 1) % 2048], cnt[g % 32]} : (src[(g + 7) % 2048] ? 2'd2 : 2'd1);
    end
  endgenerate
  reg [63:0] acc = 0;
  reg [10:0] ix = 0;
  always @(posedge clk) begin
    ux <= u[0] & cnt[0];
    cnt <= cnt + 32'd1;
    src <= {src[2046:0], src[2047] ^ cnt[3] ^ src[1000]};
    ix <= cnt[10:0];
    acc <= acc + big[(ix % 2000) * 2 +: 64];
  end
  initial begin
    #100000;
    $display("done %0d %h", cnt, acc);
    $finish;
  end
endmodule
