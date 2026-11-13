// LRM 18.4 / 18.5.8 / 7.2: random unpacked structs holding dynamic arrays, queues, associative
// arrays and two-dimensional arrays
function automatic void chk(string id, bit ok); $display("%s %s", ok ? "PASS" : "FAIL", id); endfunction
//// PROBE struct_dyn
module t;
  typedef struct { rand int arr[]; } dyn_t;
  typedef struct { rand int arr[$]; } que_t;
  class C; rand dyn_t s2; rand que_t s3;
    constraint c { foreach (s2.arr[i]) s2.arr[i] inside {[10:20]}; foreach (s3.arr[i]) s3.arr[i] inside {[100:200]}; }
    function new(); s2.arr = new[3]; s3.arr.push_back(1); s3.arr.push_back(2); endfunction endclass
  C o = new; int ok = 1; int shape = 1;
  initial begin
    for (int n = 0; n < 20; n++) begin
      if (!o.randomize()) ok = 0;
      foreach (o.s2.arr[i]) if (!(o.s2.arr[i] inside {[10:20]})) ok = 0;
      foreach (o.s3.arr[i]) if (!(o.s3.arr[i] inside {[100:200]})) ok = 0;
      if (o.s2.arr.size() != 3 || o.s3.arr.size() != 2) shape = 0;
    end
    chk("struct.dyn-and-queue-members", ok); chk("struct.shape-kept", shape); $finish;
  end
endmodule
//// PROBE struct_dyn_size
module t;
  typedef struct { rand bit [7:0] arr[]; rand int n; } s_t;
  class C; rand s_t s;
    constraint c { s.n inside {[2:5]}; s.arr.size() == s.n; foreach (s.arr[i]) s.arr[i] == 8'(i + 1); }
  endclass
  C o = new; int ok = 1;
  initial begin
    for (int k = 0; k < 20; k++) begin
      if (!o.randomize()) ok = 0;
      else begin
        if (o.s.arr.size() != o.s.n || o.s.n < 2 || o.s.n > 5) ok = 0;
        foreach (o.s.arr[i]) if (o.s.arr[i] != i + 1) ok = 0;
      end
    end
    chk("struct.dyn-member-size", ok); $finish;
  end
endmodule
//// PROBE struct_assoc
module t;
  typedef struct { rand int arr[string]; } as_t;
  class C; rand as_t s4;
    constraint c { s4.arr["one"] inside {[10:50]}; s4.arr["two"] inside {[51:100]}; s4.arr["three"] inside {[101:150]}; }
    function new(); s4.arr["one"] = 1000; s4.arr["two"] = 2000; s4.arr["three"] = 3000; endfunction endclass
  C o = new; int ok = 1;
  initial begin
    for (int n = 0; n < 20; n++) begin
      if (!o.randomize()) ok = 0;
      else if (!(o.s4.arr["one"] inside {[10:50]} && o.s4.arr["two"] inside {[51:100]} && o.s4.arr["three"] inside {[101:150]} && o.s4.arr.size() == 3)) ok = 0;
    end
    chk("struct.assoc-member", ok); $finish;
  end
endmodule
//// PROBE struct_mixed
module t;
  typedef struct { rand int mix_arr[3][]; } mx_t;
  typedef struct { rand int arr[2][3]; } md_t;
  class C; rand mx_t s6; rand md_t s5;
    constraint c { foreach (s6.mix_arr[i, j]) s6.mix_arr[i][j] inside {[50:100]}; foreach (s5.arr[i, j]) s5.arr[i][j] inside {[0:9]}; }
    function new(); foreach (s6.mix_arr[i]) s6.mix_arr[i] = new[i + 1]; s5.arr = '{ '{default:0}, '{default:0} }; endfunction endclass
  C o = new; int ok = 1; int shape = 1;
  initial begin
    for (int n = 0; n < 10; n++) begin
      if (!o.randomize()) ok = 0;
      foreach (o.s6.mix_arr[i, j]) if (!(o.s6.mix_arr[i][j] inside {[50:100]})) ok = 0;
      foreach (o.s5.arr[i, j]) if (!(o.s5.arr[i][j] inside {[0:9]})) ok = 0;
      foreach (o.s6.mix_arr[i]) if (o.s6.mix_arr[i].size() != i + 1) shape = 0;
    end
    chk("struct.fixed-outer-dynamic-rows", ok); chk("struct.rows-shape-kept", shape); $finish;
  end
endmodule
