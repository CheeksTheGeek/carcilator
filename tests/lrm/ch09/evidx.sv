`include "chk.svh"
// event expressions with a variable index or handle (9.4.2): a change of the index retriggers
//@rule 9.4.2-event-var-index-index-change
module r_9_4_2_event_var_index_index_change;
  int a [4]; int i = 1; int n = 0;
  initial begin a[1] = 0; a[2] = 5; fork begin @(a[i]); n++; end begin #1 i = 2; end join_none
    #3 `CHK("9.4.2-event-var-index-index-change", n == 1) end
endmodule
//@rule 9.4.2-event-var-index-same-value-quiet
module r_9_4_2_event_var_index_same_value_quiet;
  int a [4]; int i = 1; int n = 0;
  initial begin
    fork begin @(a[i]); n++; end begin #1 i = 2; #1 `CHK("9.4.2-event-var-index-same-value-quiet/a", n == 0) #1 a[2] = 1; end join_none
    #5 `CHK("9.4.2-event-var-index-same-value-quiet/b", n == 1)
  end
endmodule
//@rule 9.4.2-event-var-index-old-element-quiet
module r_9_4_2_event_var_index_old_element_quiet;
  int a [4]; int i = 1; int n = 0;
  initial begin
    fork begin @(a[i]); n++; end begin #1 i = 2; #1 a[1] = 7; end join_none
    #5 `CHK("9.4.2-event-var-index-old-element-quiet", n == 0)
  end
endmodule
//@rule 9.4.2-event-var-index-element-change
module r_9_4_2_event_var_index_element_change;
  int a [4]; int i = 2; int n = 0;
  initial begin
    fork begin @(a[i]); n++; end begin #1 a[2] = 3; end join_none
    #5 `CHK("9.4.2-event-var-index-element-change", n == 1)
  end
endmodule
//@rule 9.4.2-event-var-index-always
module r_9_4_2_event_var_index_always;
  int a [4]; int i = 1; int n = 0;
  always @(a[i]) n++;
  initial begin #1 i = 2; a[2] = 9; #1 i = 3; #1 a[2] = 8; #1 a[3] = 1;
    #1 `CHK("9.4.2-event-var-index-always", n == 3) end
endmodule
//@rule 9.4.2-event-var-index-expr
module r_9_4_2_event_var_index_expr;
  int a [4]; int i = 0; int n = 0;
  initial begin a[1] = 0; a[2] = 4;
    fork begin @(a[i+1]); n++; end begin #1 i = 1; end join_none
    #3 `CHK("9.4.2-event-var-index-expr", n == 1) end
endmodule
//@rule 9.4.2-event-var-bitselect
module r_9_4_2_event_var_bitselect;
  logic [3:0] v = 4'b0010; int i = 0; int n = 0;
  initial begin
    fork begin @(v[i]); n++; end begin #1 i = 1; end join_none
    #3 `CHK("9.4.2-event-var-bitselect", n == 1)
  end
endmodule
//@rule 9.4.2-event-var-posedge-index
module r_9_4_2_event_var_posedge_index;
  logic [3:0] v = 4'b0010; int i = 0; int n = 0;
  initial begin
    fork begin @(posedge v[i]); n++; end begin #1 i = 1; end join_none
    #3 `CHK("9.4.2-event-var-posedge-index", n == 1)
  end
endmodule
//@rule 9.4.2-event-handle-field
module r_9_4_2_event_handle_field;
  class C; int f; endclass
  C h, p, q; int n = 0;
  initial begin
    p = new; q = new; p.f = 0; q.f = 5; h = p;
    fork begin @(h.f); n++; end begin #1 h = q; end join_none
    #3 `CHK("9.4.2-event-handle-field", n == 1)
  end
endmodule
//@rule 9.4.2-event-handle-field-same-value
module r_9_4_2_event_handle_field_same_value;
  class C; int f; endclass
  C h, p, q; int n = 0;
  initial begin
    p = new; q = new; p.f = 1; q.f = 1; h = p;
    fork begin @(h.f); n++; end begin #1 h = q; #1 `CHK("9.4.2-event-handle-field-same-value/a", n == 0) q.f = 2; end join_none
    #5 `CHK("9.4.2-event-handle-field-same-value/b", n == 1)
  end
endmodule
