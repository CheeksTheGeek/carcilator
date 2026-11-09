// EXPECT-ERROR: 16.4: automatic variable passed by ref in a deferred assertion action
module t; bit x; task automatic r(ref int a); endtask
 initial begin automatic int v = 0; assert #0 (x) else r(v); end
endmodule
