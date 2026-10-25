// V3Begin coverage: named/unnamed blocks with locals, tasks, static vars, foreach, fork.
module begin_t (
    input  logic       clk,
    input  logic [3:0] a,
    output logic [3:0] y
);
  int arr [4];
  logic [7:0] vec;
  int q [$];
  int sum;

  function automatic int f(input int x);
    begin : fb
      int t;
      t = x + 1;
      return t;
    end
  endfunction

  task automatic tk(input int x);
    static int cnt = 0;
    begin
      int loc;
      loc = x;
      cnt = cnt + loc;
    end
  endtask

  always @(posedge clk) begin : blk
    int i;
    begin
      logic [3:0] inner;
      inner = a;
      y <= inner;
    end
    foreach (arr[k]) sum = sum + arr[k];
    foreach (vec[j]) sum = sum + vec[j];
    foreach (q[m]) sum = sum + q[m];
    sum = f(sum);
    tk(sum);
    $display("%m");
  end

  initial begin : init_blk
    fork : fk
      begin : f1
        sum = 1;
      end
      begin
        sum = 2;
      end
    join
  end
endmodule
