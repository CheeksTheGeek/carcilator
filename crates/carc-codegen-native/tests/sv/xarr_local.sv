// Four-state local unpacked arrays of static bodies (lane v9-xarrf; prim_arbiter_ppc, sha2 multimode):
// elements written and read by index, a dynamic index, an element out of range (LRM 7.4.6: X on a
// read, ignored on a write), whole copy to a module array, and a part select of an element.
module tb;
  reg clk = 0;
  reg [7:0] cnt = 8'h01;
  reg [3:0] sel = 0;
  logic [7:0] arr [4];
  logic [7:0] o1, o2, o3, o4;
  always #5 clk = ~clk;
  always_comb begin
    logic [7:0] t [4];
    for (int i = 0; i < 4; i++) t[i] = cnt + i;
    t[2] = 8'bx;
    o1 = t[sel[1:0]];
    o2 = t[sel];
    t[sel[1:0]] = 8'h5a;
    o3 = t[3] ^ t[0];
    t[1][3:0] = 4'hf;
    o4 = t[1];
    arr = t;
  end
  logic [7:0] r1, r2, r3, r4, r5;
  always @(posedge clk) begin
    cnt <= cnt + 8'd7;
    sel <= sel + 4'd1;
    r1 <= o1; r2 <= o2; r3 <= o3; r4 <= o4; r5 <= arr[sel[1:0]] + arr[1];
  end
  initial begin
    repeat (8) begin
      #10 $display("t=%0t %b %b %b %b %b", $time, r1, r2, r3, r4, r5);
    end
    $finish;
  end
endmodule
