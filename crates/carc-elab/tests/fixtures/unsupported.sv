module top;
  typedef union tagged { int Valid; void Invalid; } u_t;
  u_t u;
  initial u = tagged Valid(42);
endmodule
