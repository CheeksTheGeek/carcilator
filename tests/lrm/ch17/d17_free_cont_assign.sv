// EXPECT-ERROR: 17.7.1: continuous assignment to a free checker variable is illegal
checker c(logic a, b); rand bit x; assign x = a & b; endchecker
module t; endmodule
