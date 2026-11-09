// EXPECT-ERROR: 16.4: a deferred assertion action block may only be a single subroutine call (no begin-end)
module t; bit x; int n; task rp(); endtask
 initial assert #0 (x) else begin rp(); end
endmodule
