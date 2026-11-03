// A cross-coupled NOR latch built from two continuous assignments, fed only by flops: the loop
// holds state (two fixed points while set and reset are both clear), so the static schedule must
// keep it as an iterated settle loop, and the result must equal the interpreter.
module t;
  reg clk = 0;
  reg s_r = 0;
  reg r_r = 1;
  reg [31:0] lfsr = 32'hace1;
  reg [31:0] sum = 0;
  integer cyc = 0;
  wire q, qn;
  assign q = ~(r_r | qn);
  assign qn = ~(s_r | q);
  always #5 clk = ~clk;
  always @(posedge clk) begin
    lfsr <= {lfsr[30:0], lfsr[31] ^ lfsr[21] ^ lfsr[1] ^ lfsr[0]};
    cyc <= cyc + 1;
    case (lfsr[1:0])
      2'd0: begin s_r <= 1; r_r <= 0; end
      2'd1: begin s_r <= 0; r_r <= 1; end
      default: begin s_r <= 0; r_r <= 0; end
    endcase
    sum <= sum * 31 + {30'b0, q, qn};
    if (cyc == 300) begin
      $display("sum=%h", sum);
      $finish;
    end
  end
endmodule
