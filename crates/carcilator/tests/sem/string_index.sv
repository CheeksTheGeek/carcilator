// `s[i]` reads a string's byte like `s.getc(i)`, 0 out of range (t_hier_block_param_name: a
// function packing a string into bits once its call is no longer constant folded).
module t;
  function automatic logic [23:0] pack(string s);
    pack = '0;
    for (int i = 0; i < s.len() && i < 3; ++i) pack[8*(2-i)+:8] = s[i];
  endfunction
  string x;
  int n;
  initial begin
    x = "ab";
    n = 5;
    if (x[0] == 8'h61 && x[1] == "b" && x[n] == 0 && x[-1] == 0 && pack(x) == 24'h616200)
      $write("PASS\n");
    else $write("FAIL %h %h %h\n", x[0], x[n], pack(x));
    $finish;
  end
endmodule
