// A read of a four-state memory at a run-time index (lane v9-xcen): the array holds X for ever (words 8..15 are never written, word 5
// has unknown bits), and the readers take their fast body whenever the element they select is known. An index outside the array
// (rb up to 19) and an unknown index read X; the data readers see X only in the selected element.
module tb;
  reg clk = 0;
  reg [3:0] wa = 0;
  reg [3:0] ra = 0;
  reg [4:0] rb = 0;
  reg [31:0] mem [0:15];
  reg [95:0] wide [0:15];
  reg [31:0] q0, q1, q2, q3;
  reg [95:0] w0;
  wire [31:0] r0 = mem[ra];
  wire [31:0] r1 = mem[rb];
  wire [31:0] r2 = mem[ra] + mem[ra ^ 4'd1];
  wire [95:0] r3 = wide[ra];
  reg [7:0] cnt = 0;
  always #5 clk = ~clk;
  always @(posedge clk) begin
    cnt <= cnt + 1;
    if (wa < 8) begin
      mem[wa] <= (wa == 5) ? 32'h0000_00x0 : 32'h1000 + {28'd0, wa} * 32'd7;
      wide[wa] <= {3{32'h2000 + {28'd0, wa}}};
    end
    wa <= wa + 1;
    ra <= (cnt < 20) ? cnt[3:0] : (cnt < 28) ? cnt[2:0] : cnt[3:0];
    rb <= cnt[4:0];
    q0 <= r0;
    q1 <= r1;
    q2 <= r2;
    w0 <= r3;
  end
  initial begin
    repeat (40) begin
      #10 $display("t=%0t ra=%0d rb=%0d q0=%h q1=%h q2=%h w0=%h", $time, ra, rb, q0, q1, q2, w0);
    end
    $finish;
  end
endmodule
