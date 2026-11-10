// X through a logically acyclic comb loop (a handshake) and a latch-like feedback.
module tb;
  reg clk = 0;
  reg req = 0;
  reg [3:0] n = 0;
  reg hold;
  wire gnt, busy, gnt2;
  assign gnt = req & ~busy;
  assign busy = hold | gnt2;
  assign gnt2 = n[0] & hold;
  reg [3:0] cnt;
  always #5 clk = ~clk;
  always @(posedge clk) begin
    n <= n + 4'd1;
    req <= n[1];
    hold <= gnt;
    cnt <= cnt + {3'b0, gnt};
  end
  initial begin
    repeat (10) begin
      #10 $display("t=%0t req=%b gnt=%b busy=%b hold=%b cnt=%b", $time, req, gnt, busy, hold, cnt);
    end
    $finish;
  end
endmodule
