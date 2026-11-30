// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
// Probe (export task that waits) of what Carcilator's DPI offers for the SCE-MI function-based interface (5.6). One design, one line of output per probe,
// read by hand and written up in docs/ref/scemi/README.md and docs/ref/carcilator-findings.md.
`timescale 1ps/1ps
module leaf (input logic clk, input int id);
  // Table 5.3 types, imports (non-context)
  import "DPI-C" function void t_str(input string s);
  import "DPI-C" function void t_struct(input bit [39:0] s, output bit [39:0] o);
  import "DPI-C" function void t_logic(input logic [31:0] a, output logic [31:0] o);
  import "DPI-C" function void t_wide(input bit [511:0] a, output bit [511:0] o);
  import "DPI-C" function byte unsigned t_byte(input byte unsigned a, input shortint unsigned b, input longint c);
  import "DPI-C" function shortint unsigned t_ret16(input bit [47:0] a);
  // context imports and exports
  import "DPI-C" context function int c_call(input int x);
  import "DPI-C" context function int c_nest(input int x);
  import "DPI-C" context task c_task(input int x, output int r);
  import "DPI-C" context task c_wait_task(input int n);
  export "DPI-C" function e_add;
  export "DPI-C" function e_nest;
  export "DPI-C" task e_wait;
  function int e_add(input int a, input int b);
    e_add = a + b + id;
  endfunction
  // e_nest calls an import that calls an export again: import -> export -> import -> export
  function int e_nest(input int a);
    e_nest = c_call(a) + 1000;
  endfunction
  int waited = 0;
  task e_wait(input int n);
    #(n) waited = waited + n;
  endtask
  int r;
  bit [39:0] so;
  logic [31:0] lo;
  bit [511:0] wo;
  initial begin
    #1;
    t_str("hello from sv");
    t_struct(40'h12_3456_789a, so);
    $display("PROBE struct %h", so);
    t_logic(32'hzzzz_xxxx, lo);
    $display("PROBE logic %b", lo);
    t_wide({16{32'hdeadbeef}}, wo);
    $display("PROBE wide %h", wo[63:0]);
    $display("PROBE byte %0d", t_byte(8'd200, 16'd65000, -64'sd5));
    $display("PROBE ret16 %0d", t_ret16(48'h0000_0000_ffff));
    r = c_call(5);
    $display("PROBE id=%0d c_call(5) -> %0d (export called inside the import, scope of the import)", id, r);
    r = c_nest(7);
    $display("PROBE id=%0d c_nest(7) -> %0d (import -> export -> import -> export)", id, r);
    c_task(3, r);
    $display("PROBE id=%0d c_task -> %0d", id, r);
    c_wait_task(40);
    $display("PROBE id=%0d after c_wait_task at t=%0t waited=%0d", id, $time, waited);
  end
endmodule

module tb;
  logic clk = 0;
  leaf a (.clk(clk), .id(1));
  leaf b (.clk(clk), .id(2));
endmodule
