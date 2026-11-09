// EXPECT-ERROR: 15.4.5: get() argument must be a valid lvalue
module t; mailbox m = new; initial m.get(1+2); endmodule
