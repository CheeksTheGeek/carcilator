// F5: two processes woken by the same event and then by the same `#1` delay, the second reading what the first writes
// (BUFGCE_DIV.v lines 202 and 465: `always @(trig_attr) begin #1; BIN = REG; end` ... `always @(trig_attr) begin #1; case (BIN) ...`).
// The LRM leaves the order open; iverilog runs them in source order (b == 4), Verilator 5.032 and carcilator do not.
// iverilog: b=4.   Verilator 5.032 and carcilator (native): b=1 (the second process ran first), so BUFGCE_DIV does not divide by 4.
`timescale 1ps/1ps
module m;
  reg trig = 0;
  reg [3:0] bin;                    // x until the first process writes it
  reg [3:0] b = 1;
  initial begin #1 trig = ~trig; end
  always @(trig) begin #1; bin = 4; end          // process A (source order first)
  always @(trig) begin #1; case (bin) 4: b = 4; default: ; endcase end   // process B reads A's result
  initial begin #10 $display("b=%0d (source-order simulators: 4)", b); $finish; end
endmodule
module tb; m u(); endmodule
