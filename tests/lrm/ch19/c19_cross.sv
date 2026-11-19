// LRM 19.6.1.1-19.6.1.4: cross bin select expressions (binsof, &&, ||, !, intersect, with), ignore_bins
function automatic void chk(string id, bit ok); $display("%s %s", ok ? "PASS" : "FAIL", id); endfunction
function automatic bit near(real a, real b); return (a > b - 0.01) && (a < b + 0.01); endfunction
module t;
  bit [1:0] a, b;
  covergroup cg1;
    ca: coverpoint a { bins a0 = {0}; bins a1 = {1}; bins a23 = {[2:3]}; }
    cb: coverpoint b { bins b0 = {0}; bins b1 = {1}; }
    x: cross ca, cb {
      bins ab00 = binsof(ca.a0) && binsof(cb.b0);
      bins any_a1 = binsof(ca.a1);
      bins or01 = binsof(ca.a0) || binsof(cb.b1);
      ignore_bins ig = binsof(ca.a23);
    }
  endgroup
  covergroup cg2;
    ca: coverpoint a { bins a0 = {0}; bins a1 = {1}; bins a23 = {[2:3]}; }
    cb: coverpoint b { bins b0 = {0}; bins b1 = {1}; }
    x: cross ca, cb { option.cross_retain_auto_bins = 0; bins n = !binsof(ca.a0); }
  endgroup
  covergroup cg3;
    ca: coverpoint a { bins a0 = {0}; bins a1 = {1}; bins a2 = {2}; bins a3 = {3}; }
    cb: coverpoint b { bins b0 = {0}; }
    x: cross ca, cb { option.cross_retain_auto_bins = 0; bins hi = binsof(ca) intersect {[2:3]}; }
  endgroup
  covergroup cg4;
    ca: coverpoint a { bins a0 = {0}; bins a1 = {1}; bins a2 = {2}; bins a3 = {3}; }
    cb: coverpoint b { bins b0 = {0}; }
    x: cross ca, cb { option.cross_retain_auto_bins = 0; bins lo = binsof(ca) with (ca < 2); }
  endgroup
  covergroup cg5;
    ca: coverpoint a { bins a0 = {0}; bins a1 = {1}; }
    cb: coverpoint b { bins b0 = {0}; bins b1 = {1}; }
    x: cross ca, cb;   // automatic cross bins: 2 x 2 = 4
  endgroup
  covergroup cg6;
    ca: coverpoint a { bins a0 = {0}; bins a1 = {1}; bins a23 = {[2:3]}; }
    cb: coverpoint b { bins b0 = {0}; bins b1 = {1}; }
    x: cross ca, cb { bins n = !binsof(ca.a0); }   // auto bins kept for <a0,b0> and <a0,b1>: 3 bins
  endgroup
  cg6 c6 = new;
  cg1 c1 = new; cg2 c2 = new; cg3 c3 = new; cg4 c4 = new; cg5 c5 = new;
  initial begin
    a = 0; b = 0; c1.sample();
    chk("19.6.1.2.binsof-and-or-two-of-three-bins", near(c1.x.get_coverage(), 200.0 / 3));
    a = 1; b = 0; c1.sample();
    chk("19.6.1.2.binsof-single-selects-all-b", near(c1.x.get_coverage(), 100.0));
    a = 2; b = 1; c1.sample();
    chk("19.6.1.2.ignore-bins-in-cross", near(c1.x.get_coverage(), 100.0));
    a = 0; b = 0; c2.sample();
    chk("19.6.1.2.not-binsof-excludes", near(c2.x.get_coverage(), 0.0));
    a = 2; b = 1; c2.sample();
    chk("19.6.1.2.not-binsof-includes-others", near(c2.x.get_coverage(), 100.0));
    a = 1; b = 0; c3.sample();
    chk("19.6.1.3.intersect-misses", near(c3.x.get_coverage(), 0.0));
    a = 3; c3.sample();
    chk("19.6.1.3.intersect-range-hits", near(c3.x.get_coverage(), 100.0));
    a = 3; b = 0; c4.sample();
    chk("19.6.1.4.with-clause-misses", near(c4.x.get_coverage(), 0.0));
    a = 1; c4.sample();
    chk("19.6.1.4.with-clause-hits", near(c4.x.get_coverage(), 100.0));
    a = 0; b = 0; c5.sample(); a = 1; b = 1; c5.sample();
    chk("19.6.1.1.automatic-cross-bins-2x2", near(c5.x.get_coverage(), 50.0));
    a = 2; b = 1; c6.sample();
    chk("19.6.1.cross-retain-auto-bins-default", near(c6.x.get_coverage(), 100.0 / 3));
    a = 0; b = 1; c6.sample();
    chk("19.6.1.cross-retain-auto-bins-hit", near(c6.x.get_coverage(), 200.0 / 3));
    $finish;
  end
endmodule
