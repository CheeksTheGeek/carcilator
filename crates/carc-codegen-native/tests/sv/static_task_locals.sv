// A static task with locals (LRM 13.3.1: they keep their values between calls) called from a clocked
// body. Every local is assigned before it is read on every path (a `for` initialiser, a branch, an
// output argument of a function), so nothing can observe what is kept: the call runs in the static
// evaluation. It opens, writes and closes a file in the manner of the RTLMeter testbench's
// `dump_signature`.
module top;
  logic clk = 0;
  always #5 clk = ~clk;
  int cyc = 0;
  int total = 0;
  bit [7:0] mem [0:15];
  initial for (int j = 0; j < 16; j++) mem[j] = 8'(j * 7 + 1);

  function int pick(input [31:0] addr, output int idx);
    idx = int'(addr[3:0]);
    return int'(addr[4]);
  endfunction

  task dump (input int lo, input int hi);
    integer fp, i;
    int sel, ix, acc;
    fp = $fopen("/dev/null", "w");
    acc = 0;
    for (i = lo; i < hi; i = i + 1) begin
      bit [15:0] data;
      sel = pick(i, ix);
      case (sel)
        0: data = {8'h00, mem[ix]};
        default: data = {mem[ix], 8'hff};
      endcase
      $fwrite(fp, "%04X\n", data);
      acc = acc + int'(data);
    end
    $fclose(fp);
    total = total + acc;
    $display("dump %0d..%0d acc=%0d fp_ok=%0d", lo, hi, acc, fp != 0);
  endtask

  always @(negedge clk) begin
    cyc <= cyc + 1;
    if (cyc % 4 == 3) dump(cyc, cyc + 5);
    if (cyc == 14) begin
      $display("total=%0d", total);
      $finish;
    end
  end
endmodule
