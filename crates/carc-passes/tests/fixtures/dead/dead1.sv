// V3Dead fixture: unused module, unused vars/typedefs/enums/structs, functions, cells.
package pkg;
  typedef enum logic [1:0] {A0, A1, A2} en_t;
  typedef struct packed { logic [3:0] a; logic [3:0] b; } st_t;
  typedef logic [7:0] byte_t;
  typedef logic [15:0] unused_t;
  function automatic int unused_pf(int x);
    return x + 1;
  endfunction
  function automatic int used_pf(int x);
    return x + 2;
  endfunction
endpackage

module unused_mod(input logic i, output logic o);
  assign o = ~i;
endmodule

module sub(input logic [7:0] i, output logic [7:0] o);
  logic [7:0] unread;
  logic [7:0] tmp;
  pkg::byte_t bt;
  assign unread = i;
  assign tmp = i + 8'd1;
  assign bt = tmp;
  assign o = bt;
endmodule

module top(input logic clk, input logic [7:0] d, output logic [7:0] q, output int r);
  pkg::en_t e;
  pkg::st_t s;
  logic [7:0] sub_o;
  sub u_sub(.i(d), .o(sub_o));
  sub u_sub2(.i(d), .o());
  function automatic int unused_f(int x);
    return x * 3;
  endfunction
  function automatic int used_f(int x);
    return x * 2;
  endfunction
  logic [7:0] dead_v;
  always_ff @(posedge clk) begin
    q <= sub_o;
    e <= pkg::A1;
    s.a <= d[3:0];
    s.b <= d[7:4];
    r <= used_f(int'(d)) + pkg::used_pf(1);
    dead_v <= d;
  end
endmodule
