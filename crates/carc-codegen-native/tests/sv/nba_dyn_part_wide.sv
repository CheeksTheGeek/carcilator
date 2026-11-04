// Non-blocking writes to a run-time part of a wide array element (kmac sw_key_data_reg, aes key_init_q shape).
module t;
  logic clk = 0;
  always #5 clk = ~clk;
  logic [255:0] arr [2];
  logic [1:0] sel;
  logic [31:0] data;
  logic [3:0] we;
  int n = 0;
  initial begin
    arr[0] = '0; arr[1] = '0;
  end
  always_ff @(posedge clk) begin
    n <= n + 1;
    sel <= n[1:0];
    data <= 32'(n) * 32'h9e3779b1;
    we <= 4'(n) ^ 4'h5;
    for (int i = 0; i < 8; i++) begin
      if (we[i % 4] || i == 6) arr[sel[0]][32*i +: 32] <= data ^ 32'(i);
    end
    // a part that sticks out of the element is clipped, an index out of range is dropped
    if (n % 7 == 3) arr[sel[0]][250 + n[1:0] +: 16] <= 16'hbeef;
    if (n % 5 == 4) arr[sel][8 * n[3:0] +: 8] <= 8'ha5;
    $display("%0d %h %h", n, arr[0], arr[1]);
    if (n == 200) $finish;
  end
endmodule
