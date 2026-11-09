// EXPECT-ERROR: 15.4.9: get from parameterized mailbox with a non-equivalent variable type
module t; mailbox #(int) m = new; string s; initial m.get(s); endmodule
