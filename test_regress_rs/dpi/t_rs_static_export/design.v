// A context import calls an export every cycle; the call and the export stay on the static
// schedule (file `static` asserts it). The export's variable is read by the calling process.
module t;
  reg clk = 0;
  always #5 clk = ~clk;
  import "DPI-C" context function int bump(input int a);
  export "DPI-C" function note;
  int acc = 0;
  int cnt = 0;
  int seen = 0;
  function int note(input int a);
    seen = seen + a;
    return seen;
  endfunction
  always @(posedge clk) begin
    acc <= bump(cnt);
    cnt <= cnt + 1;
    if (cnt < 5 || cnt == 2000) $display("cnt=%0d acc=%0d seen=%0d", cnt, acc, seen);
    if (cnt == 2000) $finish;
  end
endmodule
