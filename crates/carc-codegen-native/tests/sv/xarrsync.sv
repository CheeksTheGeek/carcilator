// Waiters on elements of a native array that a clocked unit writes (lane v9-opx): the array is compared with the copy the
// waiters were last told eight elements at a time; an element in a chunk, in the tail past the last full chunk, a change
// that writes the old value back, and two elements of one chunk changing in one evaluation must each wake exactly the
// waiters of that element. 37 elements: four full chunks and a tail of five. (Known, not pinned here: with an event-driven reader of
// the array, both engines wake `@(mem[k])` on every store to the array, not only on a store to `mem[k]`.)
module tb;
  reg clk = 0;
  always #5 clk = ~clk;
  bit [63:0] mem [0:36];
  reg [5:0] wp;
  integer i;
  integer e0 = 0, e7 = 0, e8 = 0, e31 = 0, e32 = 0, e36 = 0;
  initial begin
    for (i = 0; i < 37; i = i + 1) mem[i] = 0;
    wp = 0;
  end
  always @(posedge clk) begin
    mem[wp] <= mem[wp] + 64'd1 + wp;
    if (wp % 2 == 0) mem[(wp + 1) % 37] <= mem[(wp + 1) % 37] + 64'd2;
    wp <= (wp == 36) ? 6'd0 : wp + 6'd1;
  end
  always @(mem[0]) e0 = e0 + 1;
  always @(mem[7]) begin e7 = e7 + 1; end
  always @(mem[8]) begin e8 = e8 + 1; end
  always @(mem[31]) begin e31 = e31 + 1; end
  always @(mem[32]) begin e32 = e32 + 1; end
  always @(mem[36]) e36 = e36 + 1;
  // an event-driven reader of the whole array (a run-time index in a process that prints: it stays on the event kernel),
  // which is what makes the array a waited-on one with an `arr_sync` function
  reg [5:0] ridx = 0;
  reg [63:0] rd;
  integer reads = 0;
  always @(posedge clk) ridx <= (ridx == 36) ? 6'd0 : ridx + 6'd1;
  always @* begin
    rd = mem[ridx];
    reads = reads + 1;
    if (reads < 0) $display("never");
  end
  // a wait on one element resumes in the time step its store lands: a store the scan missed would resume it a clock late
  initial begin wait (mem[0] >= 64'd3);  $display("%0t mem[0]  >= 3", $time); end
  initial begin wait (mem[7] >= 64'd9);  $display("%0t mem[7]  >= 9", $time); end
  initial begin wait (mem[8] >= 64'd2);  $display("%0t mem[8]  >= 2", $time); end
  initial begin wait (mem[31] >= 64'd33); $display("%0t mem[31] >= 33", $time); end
  initial begin wait (mem[32] >= 64'd2); $display("%0t mem[32] >= 2", $time); end
  initial begin wait (mem[36] >= 64'd37); $display("%0t mem[36] >= 37", $time); end
  initial begin
    #1000;
    $display("wakes %0d %0d %0d %0d %0d %0d", e0, e7, e8, e31, e32, e36);
    $display("last read %0d", rd);
    $finish;
  end
endmodule
