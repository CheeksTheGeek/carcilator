// LRM 11.4.13: arrays in an inside set: fixed, associative, mixed with plain items and ranges, string elements.
module t;
  int f[3] = '{7, 8, 9};
  int g[2:0] = '{1, 2, 3};
  int a[string];
  int k[int];
  string sq[$] = '{"x", "yy"};
  string s;
  int q[$] = '{3, 5, 9};
  initial begin
    if (8 inside {f} && !(6 inside {f})) $display("PASS 11.4.13-inside-fixed"); else $display("FAIL 11.4.13-inside-fixed");
    if (2 inside {g} && !(4 inside {g})) $display("PASS 11.4.13-inside-fixed-desc"); else $display("FAIL 11.4.13-inside-fixed-desc");
    k[10] = 33; k[20] = 44;
    if (44 inside {k} && !(10 inside {k})) $display("PASS 11.4.13-inside-assoc"); else $display("FAIL 11.4.13-inside-assoc");
    if (100 inside {1, [50:60], q, f} == 0 && 7 inside {1, [50:60], q, f} && 55 inside {1, [50:60], q, f}) $display("PASS 11.4.13-inside-mixed"); else $display("FAIL 11.4.13-inside-mixed");
    s = "yy";
    if (s inside {sq} && !("z" inside {sq})) $display("PASS 11.4.13-inside-string-queue"); else $display("FAIL 11.4.13-inside-string-queue");
    q.delete();
    if (!(5 inside {q})) $display("PASS 11.4.13-inside-empty"); else $display("FAIL 11.4.13-inside-empty");
    $finish;
  end
endmodule
