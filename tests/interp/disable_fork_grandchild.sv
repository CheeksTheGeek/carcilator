// `disable fork` reaches a grandchild whose parent branch already finished.
module t;
  initial begin
    fork
      begin
        fork
          begin #3 $display("grandchild survived"); end
        join_none
        #1;
      end
    join_none
    #2 disable fork;
    #5 $display("end");
    $finish;
  end
endmodule
