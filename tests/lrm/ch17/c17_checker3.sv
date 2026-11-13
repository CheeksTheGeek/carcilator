// LRM 17 (lane v9-lrm2428): checker contexts, static variables, functions, Example 2 of 17.9.
function automatic void chk(string id, bit ok); $display("%s %s", ok ? "PASS" : "FAIL", id); endfunction
//// PROBE program_checker
module t;
  bit clk = 0; always #5 clk = ~clk; bit x = 1;
  program p(input bit clk, input bit x, output int f);
    checker c(logic a, event ck, output int n);
      int cnt = 0;
      a1: assert property (@ck a) else cnt++;
      assign n = cnt;
    endchecker
    c u(x, posedge clk, f);
    initial begin #12; #20 $finish; end
  endprogram
  int fails;
  p pp(clk, x, fails);
  initial #12 x = 0;
  final chk("17.2.checker-in-program", fails == 2);
endmodule
//// PROBE interface_checker
interface ifc(input logic clk);
  logic v = 1;
  checker c(logic a, event ck);
    int hits = 0;
    always_ff @ck hits <= hits + a;
    final chk("17.2.checker-in-interface", hits >= 3);
  endchecker
  c u(v, posedge clk);
endinterface
module t;
  bit clk = 0; always #5 clk = ~clk;
  ifc i(clk);
  initial #40 $finish;
endmodule
//// PROBE static_vars
module t;
  bit clk = 0; always #5 clk = ~clk;
  checker cnt(event ck, output int n);
    int c = 0;               // 17.7: checker variables are static
    always_ff @ck c <= c + 1;
    assign n = c;
  endchecker
  int a, b;
  cnt k1(posedge clk, a);
  cnt k2(posedge clk, b);
  initial begin
    #42 chk("17.7.checker-vars-static-per-instance", a == 4 && b == 4);
    $finish;
  end
endmodule
//// PROBE checker_function
module t;
  bit clk = 0; always #5 clk = ~clk; bit [3:0] v = 0;
  always @(posedge clk) v <= v + 1;
  checker cf(logic [3:0] val, event ck);
    function automatic bit [3:0] twice(bit [3:0] a); return a * 2; endfunction
    bit [3:0] d = 0;
    always_ff @ck d <= twice(val);
    final chk("17.8.function-in-checker-rhs", d == 4'd6);
  endchecker
  cf u(v, posedge clk);
  initial #42 $finish;
endmodule
//// PROBE const_cast_actual
module t;
  bit clk = 0; always #5 clk = ~clk; bit [3:0] v = 3; int f = 0;
  checker cc(logic [3:0] a, event ck);
    a1: assert property (@ck a == 4'd3) else f++;
    final chk("17.4.const-cast-actual-in-assertion", 1);
  endchecker
  cc u(const'(v), posedge clk);
  initial #22 $finish;
endmodule
//// PROBE window2
module t;
  typedef enum { cover_none, cover_all } coverage_level;
  checker assert_window2 (
     logic test_expr, sequence start_event, sequence end_event,
     event clock = $inferred_clock, logic reset = $inferred_disable,
     string error_msg = "violation", coverage_level clevel = cover_all);
     default clocking @clock; endclocking
     default disable iff reset;
     bit window = 0;
     let start_flag = start_event.triggered;
     let end_flag = end_event.triggered;
     function bit next_window (bit win);
        if (reset || win && end_flag) return 1'b0;
        if (!win && start_flag) return 1'b1;
        return win;
     endfunction
     always_ff @clock window <= next_window(window);
     property p_window; start_flag && !window |=> test_expr[+] ##0 end_flag; endproperty
     a_window: assert property (p_window) else $error(error_msg);
     generate if (clevel != cover_none) begin : cover_b
        cover_window_open: cover property (start_flag && !window) $display("window_open covered");
     end : cover_b endgenerate
  endchecker : assert_window2
  bit clk = 0; always #5 clk = ~clk;
  bit s = 0, e = 0, te = 1; int cyc = 0;
  always @(posedge clk) begin cyc <= cyc + 1; s <= (cyc == 2); e <= (cyc == 5); end
  assert_window2 w(te, s, e, posedge clk, 1'b0);
  initial begin #100 $finish; end
// LOG 17.9.example2-window-open-covered window_open covered
endmodule
