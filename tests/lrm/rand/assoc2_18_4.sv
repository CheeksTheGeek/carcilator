// LRM 18.4: associative arrays whose elements are arrays (two levels). All leaves are randomized,
// the keys and the sizes are not (the size and index values of an associative array are not
// randomizable); a leaf is constrained through its keys.
function automatic void chk(string id, bit ok); $display("%s %s", ok ? "PASS" : "FAIL", id); endfunction
class C;
  rand int s2[string][int];
  rand int i2[int][bit [5:0]];
  rand int f2[string][2];
  rand int q2[int][$];
  rand bit [31:0] w2[bit [64:0]][bit [128:0]];
  constraint c {
    s2["k1"][2000] == 100;
    s2["k2"][3000] inside {200, 300};
    i2[40000][6'd30] == 60;
    f2["x"][1] == 7;
    f2["x"][0] < f2["y"][0];
    f2["y"][0] < 10;
    q2[5][1] == 9;
    w2[65'd6][129'd6] == 32'd32;
    w2[65'h1FFFFFFFFFFFFFFFF][129'h1FFFFFFFFFFFFFFFFFFFFFFFF] == 32'hBADF00D;
  }
  function new();
    s2 = '{"k1": '{2000: 0, 1: 0}, "k2": '{3000: 0}};
    i2 = '{40000: '{6'd30: 0, 6'd31: 0}};
    f2["x"][0] = 0; f2["x"][1] = 0; f2["y"][0] = 0; f2["y"][1] = 0;
    q2[5] = {1, 2, 3};
    q2[2] = {4};
    w2[65'd6][129'd6] = 0;
    w2[65'h1FFFFFFFFFFFFFFFF][129'h1FFFFFFFFFFFFFFFFFFFFFFFF] = 0;
    w2[65'd6][129'd7] = 0;
  endfunction
endclass
module t;
  C o = new;
  bit ok, good, moved;
  int first_other;
  initial begin
    good = 1; moved = 0; first_other = 0;
    repeat (20) begin
      ok = o.randomize();
      good &= ok;
      good &= o.s2["k1"][2000] == 100 && (o.s2["k2"][3000] == 200 || o.s2["k2"][3000] == 300);
      good &= o.i2[40000][6'd30] == 60 && o.f2["x"][1] == 7;
      good &= o.f2["x"][0] < o.f2["y"][0] && o.f2["y"][0] < 10;
      good &= o.q2[5][1] == 9 && o.w2[65'd6][129'd6] == 32'd32;
      good &= o.w2[65'h1FFFFFFFFFFFFFFFF][129'h1FFFFFFFFFFFFFFFFFFFFFFFF] == 32'hBADF00D;
      if (first_other == 0) first_other = o.s2["k1"][1];
      else if (o.s2["k1"][1] != first_other) moved = 1;
    end
    chk("18.4.assoc-of-arrays-constraints", good);
    chk("18.4.assoc-of-arrays-keys-and-sizes-kept",
        o.s2.size() == 2 && o.s2["k1"].size() == 2 && o.s2["k2"].size() == 1 && o.i2[40000].size() == 2
        && o.f2.size() == 2 && o.q2.size() == 2 && o.q2[5].size() == 3 && o.q2[2].size() == 1
        && o.w2.size() == 2 && o.w2[65'd6].size() == 2);
    chk("18.4.assoc-of-arrays-other-leaves-random", moved);
    $finish;
  end
endmodule
