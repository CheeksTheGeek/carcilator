// chandle as a function argument/result, compared and defaulting to null.
module t;
  chandle c, d;
  function chandle id(chandle i);
    id = i;
  endfunction
  initial begin
    $display("c null: %b", c == null);
    d = id(c);
    $display("same: %b", d === c);
    c = null;
    $display("null again: %b", c == null);
    $finish;
  end
endmodule
