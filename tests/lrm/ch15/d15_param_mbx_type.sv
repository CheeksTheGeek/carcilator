// EXPECT-ERROR: 15.3.2/15.4: mailbox put of wrong type to a parameterized mailbox
module t; mailbox #(string) m = new; initial m.put(1.5); endmodule
