// naming: non-top module signals (__PVT__), C++ keyword clashes, packed/unpacked struct members
module name_sub (input logic [7:0] a, output logic [7:0] y);
  logic [7:0] register;
  logic [7:0] template;
  typedef struct packed { logic [3:0] get; logic [3:0] set; } ps_t;
  typedef struct { logic [3:0] hi; logic [3:0] lo; } us_t;
  ps_t ps;
  us_t us;
  always_comb begin
    register = a ^ 8'h5a;
    ps = register;
    us.hi = ps.get;
    us.lo = ps.set;
    template = {us.lo, us.hi};
    y = template + register;
  end
endmodule

module name_misc (input logic [7:0] a, output logic [7:0] y);
  name_sub u (.a(a), .y(y));
endmodule
