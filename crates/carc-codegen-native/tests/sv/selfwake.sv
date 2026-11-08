// An `always @(runner)` thread whose body changes `runner` itself fires again for that change (t_scheduling_5):
// the event terms of an event-driven thread on a native field must take the start-of-run snapshot.
module t;
  reg clk = 0;
  always #5 clk = ~clk;
  reg start = 0;
  reg [31:0] count;
  reg [31:0] runner = 0;
  always @(posedge start) count = 0;
  always @(posedge start) runner = 3;
  always @(runner) begin
    if (runner > 0) begin
      $display("count=%0d runner=%0d", count, runner);
      count = count + 1;
      runner = runner - 1;
    end
  end
  reg [15:0] free = 0;
  always @(posedge clk) free <= free + 16'd1;
  reg [7:0] cyc = 0;
  always @(posedge clk) begin
    cyc <= cyc + 8'd1;
    case (cyc)
      8'd00: start <= 1'b0;
      8'd01: start <= 1'b1;
      8'd02: $display("Final count=%0d", count);
      default: $finish;
    endcase
  end
endmodule
