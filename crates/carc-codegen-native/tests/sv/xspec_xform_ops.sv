// Four-state operators at the widths of the plane types (lane v8-xform): 7 (u8), 33 (u64), 65 (u128), 129 and 200 (limbs).
// Registers that are never reset hold X; an intermittent X source and signed values exercise the four-state and the fast body.
module xspec_xform_ops;
  logic clk = 0;
  logic [31:0] cnt = 0;
  always #5 clk = ~clk;
  always @(posedge clk) cnt <= cnt + 1;
  wire [7:0] idx = cnt[7:0];
  // ---- width 7
  logic [6:0] a7, b7, c7 = 0, x7;
  logic signed [6:0] sa7, sb7;
  logic [6:0] r_and7, r_or7, r_xor7, r_xnor7, r_add7, r_sub7, r_mul7, r_div7, r_mod7, r_shl7, r_shr7, r_not7, r_neg7, r_mux7;
  logic signed [6:0] r_ashr7, r_sdiv7, r_smod7;
  logic [13:0] r_cat7;  logic [6:0] r_rep7, r_sel7;
  logic r_eq7, r_ne7, r_ceq7, r_cne7, r_weq7, r_lt7, r_ge7, r_slt7, r_sge7, r_ra7, r_ro7, r_rx7, r_ln7, r_la7, r_lo7, r_bit7;
  logic [3:0] r_part7; logic [31:0] r_cnt7;
  always @(posedge clk) begin
    c7 <= {7{cnt[0]}} ^ (c7 << 1) ^ cnt;
    x7 <= cnt[3] ? {7{1'bx}} : c7;
    if (cnt == 9) a7 <= c7;
    if (cnt == 11) b7 <= ~c7;
    if (cnt == 13) sa7 <= c7;
    if (cnt == 15) sb7 <= -c7 - 1;
    r_and7 <= a7 & x7;   r_or7 <= a7 | x7;   r_xor7 <= a7 ^ x7;  r_xnor7 <= a7 ~^ b7;
    r_add7 <= a7 + x7;   r_sub7 <= b7 - c7;   r_mul7 <= a7 * (c7 | 1);
    r_div7 <= b7 / (x7 | 1); r_mod7 <= b7 % (c7 | 1);
    r_sdiv7 <= sb7 / $signed(c7 | 1); r_smod7 <= sb7 % $signed(c7 | 1);
    r_shl7 <= x7 << cnt[2:0];   r_shr7 <= b7 >> cnt[3:0];   r_ashr7 <= sb7 >>> cnt[3:0];
    r_not7 <= ~x7;  r_neg7 <= -a7;
    r_cat7 <= {a7, x7};  r_rep7 <= {2{x7[4:0]}};
    r_sel7 <= c7 >> idx[5:0];
    r_mux7 <= cnt[1] ? x7 : c7;
    r_eq7 <= a7 == x7;   r_ne7 <= a7 != b7;   r_ceq7 <= x7 === a7;  r_cne7 <= x7 !== a7;  r_weq7 <= a7 ==? x7;
    r_lt7 <= a7 < x7;   r_ge7 <= b7 >= c7;   r_slt7 <= sa7 < sb7;   r_sge7 <= sb7 >= $signed(x7);
    r_ra7 <= &x7;  r_ro7 <= |x7;  r_rx7 <= ^x7;  r_ln7 <= !x7;  r_la7 <= a7 && x7;  r_lo7 <= x7 || c7;
    r_bit7 <= x7[idx % 10];   r_part7 <= c7[(idx % 7) +: 4];
    r_cnt7 <= $countones(x7) + $countones(c7);
  end
  // ---- width 33
  logic [32:0] a33, b33, c33 = 0, x33;
  logic signed [32:0] sa33, sb33;
  logic [32:0] r_and33, r_or33, r_xor33, r_xnor33, r_add33, r_sub33, r_mul33, r_div33, r_mod33, r_shl33, r_shr33, r_not33, r_neg33, r_mux33;
  logic signed [32:0] r_ashr33, r_sdiv33, r_smod33;
  logic [65:0] r_cat33;  logic [32:0] r_rep33, r_sel33;
  logic r_eq33, r_ne33, r_ceq33, r_cne33, r_weq33, r_lt33, r_ge33, r_slt33, r_sge33, r_ra33, r_ro33, r_rx33, r_ln33, r_la33, r_lo33, r_bit33;
  logic [3:0] r_part33; logic [31:0] r_cnt33;
  always @(posedge clk) begin
    c33 <= {33{cnt[0]}} ^ (c33 << 1) ^ cnt;
    x33 <= cnt[3] ? {33{1'bx}} : c33;
    if (cnt == 9) a33 <= c33;
    if (cnt == 11) b33 <= ~c33;
    if (cnt == 13) sa33 <= c33;
    if (cnt == 15) sb33 <= -c33 - 1;
    r_and33 <= a33 & x33;   r_or33 <= a33 | x33;   r_xor33 <= a33 ^ x33;  r_xnor33 <= a33 ~^ b33;
    r_add33 <= a33 + x33;   r_sub33 <= b33 - c33;   r_mul33 <= a33 * (c33 | 1);
    r_div33 <= b33 / (x33 | 1); r_mod33 <= b33 % (c33 | 1);
    r_sdiv33 <= sb33 / $signed(c33 | 1); r_smod33 <= sb33 % $signed(c33 | 1);
    r_shl33 <= x33 << cnt[2:0];   r_shr33 <= b33 >> cnt[3:0];   r_ashr33 <= sb33 >>> cnt[3:0];
    r_not33 <= ~x33;  r_neg33 <= -a33;
    r_cat33 <= {a33, x33};  r_rep33 <= {7{x33[4:0]}};
    r_sel33 <= c33 >> idx[5:0];
    r_mux33 <= cnt[1] ? x33 : c33;
    r_eq33 <= a33 == x33;   r_ne33 <= a33 != b33;   r_ceq33 <= x33 === a33;  r_cne33 <= x33 !== a33;  r_weq33 <= a33 ==? x33;
    r_lt33 <= a33 < x33;   r_ge33 <= b33 >= c33;   r_slt33 <= sa33 < sb33;   r_sge33 <= sb33 >= $signed(x33);
    r_ra33 <= &x33;  r_ro33 <= |x33;  r_rx33 <= ^x33;  r_ln33 <= !x33;  r_la33 <= a33 && x33;  r_lo33 <= x33 || c33;
    r_bit33 <= x33[idx % 36];   r_part33 <= c33[(idx % 33) +: 4];
    r_cnt33 <= $countones(x33) + $countones(c33);
  end
  // ---- width 65
  logic [64:0] a65, b65, c65 = 0, x65;
  logic signed [64:0] sa65, sb65;
  logic [64:0] r_and65, r_or65, r_xor65, r_xnor65, r_add65, r_sub65, r_mul65, r_div65, r_mod65, r_shl65, r_shr65, r_not65, r_neg65, r_mux65;
  logic signed [64:0] r_ashr65, r_sdiv65, r_smod65;
  logic [129:0] r_cat65;  logic [64:0] r_rep65, r_sel65;
  logic r_eq65, r_ne65, r_ceq65, r_cne65, r_weq65, r_lt65, r_ge65, r_slt65, r_sge65, r_ra65, r_ro65, r_rx65, r_ln65, r_la65, r_lo65, r_bit65;
  logic [3:0] r_part65; logic [31:0] r_cnt65;
  always @(posedge clk) begin
    c65 <= {65{cnt[0]}} ^ (c65 << 1) ^ cnt;
    x65 <= cnt[3] ? {65{1'bx}} : c65;
    if (cnt == 9) a65 <= c65;
    if (cnt == 11) b65 <= ~c65;
    if (cnt == 13) sa65 <= c65;
    if (cnt == 15) sb65 <= -c65 - 1;
    r_and65 <= a65 & x65;   r_or65 <= a65 | x65;   r_xor65 <= a65 ^ x65;  r_xnor65 <= a65 ~^ b65;
    r_add65 <= a65 + x65;   r_sub65 <= b65 - c65;   r_mul65 <= a65 * (c65 | 1);
    r_div65 <= b65 / (x65 | 1); r_mod65 <= b65 % (c65 | 1);
    r_sdiv65 <= sb65 / $signed(c65 | 1); r_smod65 <= sb65 % $signed(c65 | 1);
    r_shl65 <= x65 << cnt[2:0];   r_shr65 <= b65 >> cnt[3:0];   r_ashr65 <= sb65 >>> cnt[3:0];
    r_not65 <= ~x65;  r_neg65 <= -a65;
    r_cat65 <= {a65, x65};  r_rep65 <= {14{x65[4:0]}};
    r_sel65 <= c65 >> idx[5:0];
    r_mux65 <= cnt[1] ? x65 : c65;
    r_eq65 <= a65 == x65;   r_ne65 <= a65 != b65;   r_ceq65 <= x65 === a65;  r_cne65 <= x65 !== a65;  r_weq65 <= a65 ==? x65;
    r_lt65 <= a65 < x65;   r_ge65 <= b65 >= c65;   r_slt65 <= sa65 < sb65;   r_sge65 <= sb65 >= $signed(x65);
    r_ra65 <= &x65;  r_ro65 <= |x65;  r_rx65 <= ^x65;  r_ln65 <= !x65;  r_la65 <= a65 && x65;  r_lo65 <= x65 || c65;
    r_bit65 <= x65[idx % 68];   r_part65 <= c65[(idx % 65) +: 4];
    r_cnt65 <= $countones(x65) + $countones(c65);
  end
  // ---- width 129
  logic [128:0] a129, b129, c129 = 0, x129;
  logic signed [128:0] sa129, sb129;
  logic [128:0] r_and129, r_or129, r_xor129, r_xnor129, r_add129, r_sub129, r_mul129, r_div129, r_mod129, r_shl129, r_shr129, r_not129, r_neg129, r_mux129;
  logic signed [128:0] r_ashr129, r_sdiv129, r_smod129;
  logic [257:0] r_cat129;  logic [128:0] r_rep129, r_sel129;
  logic r_eq129, r_ne129, r_ceq129, r_cne129, r_weq129, r_lt129, r_ge129, r_slt129, r_sge129, r_ra129, r_ro129, r_rx129, r_ln129, r_la129, r_lo129, r_bit129;
  logic [3:0] r_part129; logic [31:0] r_cnt129;
  always @(posedge clk) begin
    c129 <= {129{cnt[0]}} ^ (c129 << 1) ^ cnt;
    x129 <= cnt[3] ? {129{1'bx}} : c129;
    if (cnt == 9) a129 <= c129;
    if (cnt == 11) b129 <= ~c129;
    if (cnt == 13) sa129 <= c129;
    if (cnt == 15) sb129 <= -c129 - 1;
    r_and129 <= a129 & x129;   r_or129 <= a129 | x129;   r_xor129 <= a129 ^ x129;  r_xnor129 <= a129 ~^ b129;
    r_add129 <= a129 + x129;   r_sub129 <= b129 - c129;   r_mul129 <= a129 * (c129 | 1);
    r_div129 <= b129 / (x129 | 1); r_mod129 <= b129 % (c129 | 1);
    r_sdiv129 <= sb129 / $signed(c129 | 1); r_smod129 <= sb129 % $signed(c129 | 1);
    r_shl129 <= x129 << cnt[2:0];   r_shr129 <= b129 >> cnt[3:0];   r_ashr129 <= sb129 >>> cnt[3:0];
    r_not129 <= ~x129;  r_neg129 <= -a129;
    r_cat129 <= {a129, x129};  r_rep129 <= {26{x129[4:0]}};
    r_sel129 <= c129 >> idx[5:0];
    r_mux129 <= cnt[1] ? x129 : c129;
    r_eq129 <= a129 == x129;   r_ne129 <= a129 != b129;   r_ceq129 <= x129 === a129;  r_cne129 <= x129 !== a129;  r_weq129 <= a129 ==? x129;
    r_lt129 <= a129 < x129;   r_ge129 <= b129 >= c129;   r_slt129 <= sa129 < sb129;   r_sge129 <= sb129 >= $signed(x129);
    r_ra129 <= &x129;  r_ro129 <= |x129;  r_rx129 <= ^x129;  r_ln129 <= !x129;  r_la129 <= a129 && x129;  r_lo129 <= x129 || c129;
    r_bit129 <= x129[idx % 132];   r_part129 <= c129[(idx % 129) +: 4];
    r_cnt129 <= $countones(x129) + $countones(c129);
  end
  // ---- width 200
  logic [199:0] a200, b200, c200 = 0, x200;
  logic signed [199:0] sa200, sb200;
  logic [199:0] r_and200, r_or200, r_xor200, r_xnor200, r_add200, r_sub200, r_mul200, r_div200, r_mod200, r_shl200, r_shr200, r_not200, r_neg200, r_mux200;
  logic signed [199:0] r_ashr200, r_sdiv200, r_smod200;
  logic [399:0] r_cat200;  logic [199:0] r_rep200, r_sel200;
  logic r_eq200, r_ne200, r_ceq200, r_cne200, r_weq200, r_lt200, r_ge200, r_slt200, r_sge200, r_ra200, r_ro200, r_rx200, r_ln200, r_la200, r_lo200, r_bit200;
  logic [3:0] r_part200; logic [31:0] r_cnt200;
  always @(posedge clk) begin
    c200 <= {200{cnt[0]}} ^ (c200 << 1) ^ cnt;
    x200 <= cnt[3] ? {200{1'bx}} : c200;
    if (cnt == 9) a200 <= c200;
    if (cnt == 11) b200 <= ~c200;
    if (cnt == 13) sa200 <= c200;
    if (cnt == 15) sb200 <= -c200 - 1;
    r_and200 <= a200 & x200;   r_or200 <= a200 | x200;   r_xor200 <= a200 ^ x200;  r_xnor200 <= a200 ~^ b200;
    r_add200 <= a200 + x200;   r_sub200 <= b200 - c200;   r_mul200 <= a200 * (c200 | 1);
    r_div200 <= b200 / (x200 | 1); r_mod200 <= b200 % (c200 | 1);
    r_sdiv200 <= sb200 / $signed(c200 | 1); r_smod200 <= sb200 % $signed(c200 | 1);
    r_shl200 <= x200 << cnt[2:0];   r_shr200 <= b200 >> cnt[3:0];   r_ashr200 <= sb200 >>> cnt[3:0];
    r_not200 <= ~x200;  r_neg200 <= -a200;
    r_cat200 <= {a200, x200};  r_rep200 <= {41{x200[4:0]}};
    r_sel200 <= c200 >> idx[5:0];
    r_mux200 <= cnt[1] ? x200 : c200;
    r_eq200 <= a200 == x200;   r_ne200 <= a200 != b200;   r_ceq200 <= x200 === a200;  r_cne200 <= x200 !== a200;  r_weq200 <= a200 ==? x200;
    r_lt200 <= a200 < x200;   r_ge200 <= b200 >= c200;   r_slt200 <= sa200 < sb200;   r_sge200 <= sb200 >= $signed(x200);
    r_ra200 <= &x200;  r_ro200 <= |x200;  r_rx200 <= ^x200;  r_ln200 <= !x200;  r_la200 <= a200 && x200;  r_lo200 <= x200 || c200;
    r_bit200 <= x200[idx % 203];   r_part200 <= c200[(idx % 200) +: 4];
    r_cnt200 <= $countones(x200) + $countones(c200);
  end
  integer k;
  initial begin
    for (k = 0; k < 60; k = k + 1) begin
      @(posedge clk); #1;
      if (k % 5 == 4) begin
        $display("7 %0d and=%h or=%h xor=%h xnor=%h add=%h sub=%h mul=%h div=%h mod=%h sdiv=%h smod=%h", k, r_and7, r_or7, r_xor7, r_xnor7, r_add7, r_sub7, r_mul7, r_div7, r_mod7, r_sdiv7, r_smod7);
        $display("7 shl=%h shr=%h ashr=%h not=%h neg=%h cat=%h rep=%h sel=%h mux=%h", r_shl7, r_shr7, r_ashr7, r_not7, r_neg7, r_cat7, r_rep7, r_sel7, r_mux7);
        $display("7 eq=%b ne=%b ceq=%b cne=%b weq=%b lt=%b ge=%b slt=%b sge=%b ra=%b ro=%b rx=%b ln=%b la=%b lo=%b bit=%b part=%h cnt=%0d", r_eq7, r_ne7, r_ceq7, r_cne7, r_weq7, r_lt7, r_ge7, r_slt7, r_sge7, r_ra7, r_ro7, r_rx7, r_ln7, r_la7, r_lo7, r_bit7, r_part7, r_cnt7);
        $display("33 %0d and=%h or=%h xor=%h xnor=%h add=%h sub=%h mul=%h div=%h mod=%h sdiv=%h smod=%h", k, r_and33, r_or33, r_xor33, r_xnor33, r_add33, r_sub33, r_mul33, r_div33, r_mod33, r_sdiv33, r_smod33);
        $display("33 shl=%h shr=%h ashr=%h not=%h neg=%h cat=%h rep=%h sel=%h mux=%h", r_shl33, r_shr33, r_ashr33, r_not33, r_neg33, r_cat33, r_rep33, r_sel33, r_mux33);
        $display("33 eq=%b ne=%b ceq=%b cne=%b weq=%b lt=%b ge=%b slt=%b sge=%b ra=%b ro=%b rx=%b ln=%b la=%b lo=%b bit=%b part=%h cnt=%0d", r_eq33, r_ne33, r_ceq33, r_cne33, r_weq33, r_lt33, r_ge33, r_slt33, r_sge33, r_ra33, r_ro33, r_rx33, r_ln33, r_la33, r_lo33, r_bit33, r_part33, r_cnt33);
        $display("65 %0d and=%h or=%h xor=%h xnor=%h add=%h sub=%h mul=%h div=%h mod=%h sdiv=%h smod=%h", k, r_and65, r_or65, r_xor65, r_xnor65, r_add65, r_sub65, r_mul65, r_div65, r_mod65, r_sdiv65, r_smod65);
        $display("65 shl=%h shr=%h ashr=%h not=%h neg=%h cat=%h rep=%h sel=%h mux=%h", r_shl65, r_shr65, r_ashr65, r_not65, r_neg65, r_cat65, r_rep65, r_sel65, r_mux65);
        $display("65 eq=%b ne=%b ceq=%b cne=%b weq=%b lt=%b ge=%b slt=%b sge=%b ra=%b ro=%b rx=%b ln=%b la=%b lo=%b bit=%b part=%h cnt=%0d", r_eq65, r_ne65, r_ceq65, r_cne65, r_weq65, r_lt65, r_ge65, r_slt65, r_sge65, r_ra65, r_ro65, r_rx65, r_ln65, r_la65, r_lo65, r_bit65, r_part65, r_cnt65);
        $display("129 %0d and=%h or=%h xor=%h xnor=%h add=%h sub=%h mul=%h div=%h mod=%h sdiv=%h smod=%h", k, r_and129, r_or129, r_xor129, r_xnor129, r_add129, r_sub129, r_mul129, r_div129, r_mod129, r_sdiv129, r_smod129);
        $display("129 shl=%h shr=%h ashr=%h not=%h neg=%h cat=%h rep=%h sel=%h mux=%h", r_shl129, r_shr129, r_ashr129, r_not129, r_neg129, r_cat129, r_rep129, r_sel129, r_mux129);
        $display("129 eq=%b ne=%b ceq=%b cne=%b weq=%b lt=%b ge=%b slt=%b sge=%b ra=%b ro=%b rx=%b ln=%b la=%b lo=%b bit=%b part=%h cnt=%0d", r_eq129, r_ne129, r_ceq129, r_cne129, r_weq129, r_lt129, r_ge129, r_slt129, r_sge129, r_ra129, r_ro129, r_rx129, r_ln129, r_la129, r_lo129, r_bit129, r_part129, r_cnt129);
        $display("200 %0d and=%h or=%h xor=%h xnor=%h add=%h sub=%h mul=%h div=%h mod=%h sdiv=%h smod=%h", k, r_and200, r_or200, r_xor200, r_xnor200, r_add200, r_sub200, r_mul200, r_div200, r_mod200, r_sdiv200, r_smod200);
        $display("200 shl=%h shr=%h ashr=%h not=%h neg=%h cat=%h rep=%h sel=%h mux=%h", r_shl200, r_shr200, r_ashr200, r_not200, r_neg200, r_cat200, r_rep200, r_sel200, r_mux200);
        $display("200 eq=%b ne=%b ceq=%b cne=%b weq=%b lt=%b ge=%b slt=%b sge=%b ra=%b ro=%b rx=%b ln=%b la=%b lo=%b bit=%b part=%h cnt=%0d", r_eq200, r_ne200, r_ceq200, r_cne200, r_weq200, r_lt200, r_ge200, r_slt200, r_sge200, r_ra200, r_ro200, r_rx200, r_ln200, r_la200, r_lo200, r_bit200, r_part200, r_cnt200);
      end
    end
    $finish;
  end
endmodule
