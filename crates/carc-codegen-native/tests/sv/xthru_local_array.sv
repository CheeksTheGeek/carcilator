// A whole unpacked array of four-state elements selected by `?:` (`round_key = sel ? key_mix : key_bytes` in the AES
// cipher core of Caliptra) is a local array of the body that the static code copies element for element, as the
// two-plane fields the native arrays hold; before, a unit with such a local had no native body, stayed on the
// event kernel and dragged everything that reads its result along. Elements of 8 bits (packed), 128 and 200 bits
// (limb arrays), with unknown bits.
module t;
  logic clk = 0;
  always #5 clk = ~clk;
  logic [7:0] na [3];
  logic [7:0] nb [3];
  logic [7:0] rn [3];
  logic [127:0] ka [2];
  logic [127:0] kb [2];
  logic [127:0] rk [2];
  logic [199:0] wa [2];
  logic [199:0] wb [2];
  logic [199:0] rw [2];
  logic [3:0] cnt;
  logic sel, sel2;
  logic [7:0] c0, c1;
  logic [127:0] d0, d1;
  logic [199:0] e0, e1;
  always_comb sel = cnt[0];
  always_comb sel2 = cnt[1];
  always_comb rn = sel ? na : nb;
  always_comb rk = sel ? ka : kb;
  always_comb rw = sel2 ? wa : wb;
  always_comb begin c0 = rn[0] ^ rn[2]; c1 = rn[1]; end
  always_comb begin d0 = rk[0]; d1 = rk[1] ^ rk[0]; end
  always_comb begin e0 = rw[0]; e1 = rw[1] ^ rw[0]; end
  always @(posedge clk) begin
    cnt <= cnt + 1;
    na[0] <= {2{cnt}};
    na[1] <= 8'h3c;
    nb[0] <= 8'h81;
    nb[2] <= {cnt, 4'h5};
    ka[0] <= {32{cnt}};
    ka[1] <= ~{32{cnt}};
    kb[0] <= {16{cnt, 4'h5}};
    wa[0] <= {50{cnt}};
    wa[1] <= {200{cnt[0]}};
    wb[1] <= {25{cnt, cnt}};
  end
  initial begin
    cnt = 0;
    repeat (10) @(posedge clk) $display("t=%0t cnt=%h c=%b %b d=%h %h e=%h %h", $time, cnt, c0, c1, d0, d1, e0, e1);
    $finish;
  end
endmodule
