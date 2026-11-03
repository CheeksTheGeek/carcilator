// Array targets of clocked units. `ram` has one writer which also reads it (a synchronous RAM:
// the read of the same cycle sees the old contents) and no other clocked reader, so its queue is
// committed at the end of the writer's own dispatch arm; `shared` is read by a second clocked unit
// and keeps the second pass (that unit must see the old contents too); `two` has two writers.
// Everything must equal the interpreter's.
module t;
  reg clk = 0;
  reg [7:0] ram [15:0];
  reg [7:0] shared [15:0];
  reg [7:0] two [15:0];
  reg [7:0] q1 = 0, q2 = 0, q3 = 0, r = 1;
  reg [3:0] a = 0, a2 = 3;
  reg we = 0;
  wire [7:0] comb = ram[a2] ^ shared[a] ^ two[a2];
  reg [31:0] sum = 0;
  integer cyc = 0;
  always #5 clk = ~clk;
  always @(posedge clk) begin
    if (we) ram[a] <= r + q1;
    q1 <= ram[a2];
    ram[a2] <= q2 + 1;
  end
  always @(posedge clk) shared[a] <= r ^ q3;
  always @(posedge clk) q2 <= shared[a2] + q1;
  always @(posedge clk) two[a] <= r;
  always @(posedge clk) two[a2] <= r + 1;
  always @(posedge clk) begin
    cyc <= cyc + 1;
    r <= r * 5 + 3;
    a <= a + 5;
    a2 <= a2 + 3;
    we <= ~we;
    q3 <= comb + q2;
    sum <= sum * 33 + {q1, q2, q3, comb};
    if (cyc == 60) begin
      $display("sum=%h q1=%h q2=%h q3=%h", sum, q1, q2, q3);
      $finish;
    end
  end
endmodule
