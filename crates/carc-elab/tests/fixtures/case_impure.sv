// Case items with side effects are evaluated in order, each at most once, until one matches.
module t;
  int cnt;
  function automatic int count(int v);
    ++cnt;
    return v;
  endfunction
  function automatic int pick(int x);
    case (x)
      count(1): return 10;
      count(2), count(3): return 20;
      default: return 30;
    endcase
  endfunction
  initial begin
    cnt = 0; $display("%0d %0d", pick(1), cnt);
    cnt = 0; $display("%0d %0d", pick(3), cnt);
    cnt = 0; $display("%0d %0d", pick(4), cnt);
    $finish;
  end
endmodule
