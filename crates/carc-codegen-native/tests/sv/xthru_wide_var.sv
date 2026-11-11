// A four-state variable wider than 5632 bits that the testbench (an event-driven unit) writes is a native
// two-plane field of the schedule like the two-state one, not an opaque cell: the combinational and clocked
// logic that reads it stays static. Before, any four-state variable above 5632 bits was a kernel value that
// the schedule could not cross, so everything that read what the testbench wrote (and everything behind that)
// became event-driven (Caliptra: the register blocks' `field_storage`, 8550 bits and wider).
module t;
  logic clk = 0;
  always #5 clk = ~clk;
  logic [8999:0] fs;
  logic [31:0] lo, mid;
  logic [63:0] hi;
  logic [31:0] acc, acc2;
  always_comb lo = fs[31:0];
  always_comb mid = fs[4500 +: 32] ^ lo;
  always_comb hi = fs[8999:8936] + {32'd0, mid};
  always @(posedge clk) begin
    acc <= acc + lo;
    acc2 <= acc2 ^ hi[31:0] ^ mid;
  end
  initial begin
    acc = 0;
    acc2 = 0;
    fs[63:0] = 64'h1234;
    fs[4531:4500] = 32'hbeef;
    fs[8999:8936] = 64'd77;
    repeat (6) begin
      #10 fs[31:0] = fs[31:0] + 1;
      $display("t=%0t lo=%h mid=%h hi=%h acc=%h acc2=%h", $time, lo, mid, hi, acc, acc2);
    end
    fs[4531:4500] = 32'bx;
    #10 $display("t=%0t lo=%h mid=%h hi=%h acc=%h acc2=%h", $time, lo, mid, hi, acc, acc2);
    fs[8999:8936] = 64'bz;
    #10 $display("t=%0t lo=%h mid=%h hi=%h acc=%h acc2=%h", $time, lo, mid, hi, acc, acc2);
    $finish;
  end
endmodule
