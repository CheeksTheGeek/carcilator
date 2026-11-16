// An array whose reads mostly hit an unknown element (lane v9-dom): words 4..7 are never written, the read index walks all eight words for
// long enough that the array decides for itself at run time to guard its readers as a whole (`xdh`), and words 4.. are written late
// so the array turns known afterwards. The values must not depend on which guard is in force.
module tb;
  reg clk = 0;
  reg [11:0] cnt = 0;
  reg [2:0] ra = 0;
  reg [2:0] rb = 0;
  reg [15:0] mem [0:7];
  reg [15:0] kn [0:3];
  reg [15:0] q0, q1, q2;
  wire [15:0] r0 = mem[ra];
  wire [15:0] r1 = mem[rb] ^ mem[ra];
  wire [15:0] r2 = kn[ra[1:0]];
  always #5 clk = ~clk;
  always @(posedge clk) begin
    cnt <= cnt + 1;
    ra <= cnt[2:0] * 5 + cnt[5:3];
    rb <= cnt[4:2];
    if (cnt < 4) mem[cnt[1:0]] <= 16'h100 + cnt[1:0];
    if (cnt >= 1400 && cnt < 1404) mem[3'd4 + cnt[1:0]] <= 16'h200 + cnt[1:0];
    if (cnt < 4) kn[cnt[1:0]] <= 16'h300 + cnt[1:0];
    q0 <= r0;
    q1 <= r1;
    q2 <= r2;
  end
  initial begin
    repeat (1500) begin
      #10;
      if (cnt[7:0] == 0 || cnt > 1390) $display("t=%0t cnt=%0d ra=%0d q0=%h q1=%h q2=%h", $time, cnt, ra, q0, q1, q2);
    end
    $finish;
  end
endmodule
