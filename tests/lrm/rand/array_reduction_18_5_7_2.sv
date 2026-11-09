// LRM 18.5.7.2: array reduction methods of a rand dynamic array in a constraint.
class OrTest; rand bit [7:0] data[]; rand bit [7:0] result;
  function new(); data = new[4]; endfunction
  constraint c_size {data.size() == 4;}
  constraint c_or {result == data.or();} endclass
class AndTest; rand bit [7:0] data[]; rand bit [7:0] result;
  function new(); data = new[4]; endfunction
  constraint c_size {data.size() == 4;}
  constraint c_and {result == data.and();} endclass
module t; OrTest o = new; AndTest a = new; int f1, f2;
 initial begin repeat (20) begin
   if (!o.randomize()) f1++; else if (o.result != (o.data[0]|o.data[1]|o.data[2]|o.data[3])) f1+=100;
   if (!a.randomize()) f2++; else if (a.result != (a.data[0]&a.data[1]&a.data[2]&a.data[3])) f2+=100; end
  if (f1 == 0 && f2 == 0) $display("PASS 18.5.7.2-array-or-and"); else $display("FAIL 18.5.7.2-array-or-and %0d %0d", f1, f2); end
endmodule
