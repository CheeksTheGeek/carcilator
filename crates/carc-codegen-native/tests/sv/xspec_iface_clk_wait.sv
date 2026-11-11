// An interface instance whose `logic clk` input is connected to a two-state `bit` clock, waited on
// by `@(posedge clk)` inside an interface task that a module calls through an interface port. The
// connection is a copy with a bit -> logic cast (LRM 23.3.3.2: a continuous assignment); the only
// reader of the interface's `clk` is that wait, so the copy must still run.
interface bus_if (input logic clk);
  logic ready;
  task automatic wait_ready(output int cycles);
    cycles = 0;
    do begin
      @(posedge clk);
      cycles++;
    end while (!ready);
  endtask
endinterface

module bfm (bus_if m);
  int n;
  initial begin
    m.ready = 1'b0;
    m.wait_ready(n);
    $display("done n=%0d t=%0t", n, $time);
    $finish;
  end
endmodule

module top;
  bit core_clk;
  initial forever core_clk = #5 ~core_clk;
  // a static unit, so the schedule is not all-dynamic (an all-dynamic design runs every process as a thread)
  logic [7:0] cnt;
  always_ff @(posedge core_clk) cnt <= cnt + 8'd1;
  initial cnt = 8'd0;
  bus_if b (.clk(core_clk));
  bfm u (.m(b));
  initial #23 b.ready = 1'b1;
  initial #1000 begin $display("TIMEOUT"); $finish; end
endmodule
