// unique/unique0/priority if and case: no-match and overlap reports (LRM 12.4.2, 12.5.3)
module top;
  logic [2:0] a = 3'd0;
  int z1 = 0, z2 = 0, z3 = 0, z4 = 0, z5 = 0, z6 = 0, z7 = 0;
  always_comb begin
    unique if (a == 3'd1) z1 = 1;           // none: a!=1 (line 7 report); never overlaps
    else if (a == 3'd2) z1 = 2;
  end
  always_comb begin
    unique if (a[0]) z2 = 1;                 // overlap when a[0]&&a[1]; no-match when neither
    else if (a[1]) z2 = 2;
  end
  always_comb begin
    unique0 if (a[0]) z3 = 1;                // overlap only
    else if (a[1]) z3 = 2;
  end
  always_comb begin
    priority if (a == 3'd5) z4 = 1;          // no-match only
    else if (a == 3'd6) z4 = 2;
  end
  always_comb begin
    unique case (a)                          // overlap at 2 (items 1,2 and 2), no-match at 0,3..7 except
      3'd1, 3'd2: z5 = 1;
      3'd2: z5 = 2;
      3'd4: z5 = 4;
    endcase
  end
  always @(a) begin
    unique0 case (a)                         // overlap at 3'd3 only (clocked-like dynamic process)
      3'd3: z6 = 1;
      3'd3, 3'd5: z6 = 2;
      default: z6 = 0;
    endcase
  end
  always_comb begin
    unique if (a == 3'd7) z7 = 7;            // unique if with else: no no-match report, no overlap
    else z7 = 0;
  end
  initial begin
    for (int i = 0; i < 8; i++) begin
      #10 a = i[2:0];
    end
    #10 $display("z=%0d", z1+z2+z3+z4+z5+z6+z7);
    $finish;
  end
endmodule
