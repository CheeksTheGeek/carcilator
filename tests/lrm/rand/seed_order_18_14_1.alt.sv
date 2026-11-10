// LRM 18.14.1: a static process, and a class object made by a static declaration initializer, is
// seeded with the next value of the initialization RNG of the instance that contains it, so the
// values depend on the order of creation, not on where in the file things are written.
// The `D` lines are compared with seed_order_18_14_1.alt.sv (same source with blank and comment
// lines inserted and processes, objects and instances appended at the end): every `D` line of
// this file must appear unchanged there (run.sh).
function automatic void chk(string id, bit ok); $display("%s %s", ok ? "PASS" : "FAIL", id); endfunction
class K;
  rand int unsigned x;
endclass

// a comment

module sub;
  initial begin #1 $display("D sub %m %0d %0d", $urandom, $urandom); end
  initial begin #2 $display("D sub2 %m %0d", $urandom); end
endmodule
module t;
  sub s0();
  sub s1();


  // more
  K k0 = new;
  bit ck;
  int unsigned seen;
  initial begin : A
    #3 $display("D A %0d", $urandom);
    void'(k0.randomize());
    $display("D k0 %0d", k0.x);
    #2 $display("D A2 %0d", $urandom);
  end


  initial begin : B
    #4 $display("D B %0d", $urandom);
  end
  always @(posedge ck) begin
    $display("D al %0d", $urandom);
  end
  K k1 = new;
  initial begin
    #6 void'(k1.randomize());
    $display("D k1 %0d", k1.x);
    ck = 1;
    #1 chk("18.14.1.ran", 1);
    $finish;
  end
  initial begin : LATE
    #1 $display("D late %0d", $urandom);
  end
  sub s2();
  K k2 = new;
  initial begin #6 void'(k2.randomize()); $display("D k2 %0d", k2.x); end
endmodule
