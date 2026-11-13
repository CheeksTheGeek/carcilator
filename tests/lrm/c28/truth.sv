`define CHK(id, c) if (c) $display("PASS %s", id); else $display("FAIL %s", id);
// LRM 28.6/28.7 Tables 28-5, 28-6 (L: 0 or z, H: 1 or z accepted as x/z/the known side)
module t;
  wire w1; bufif0 g1 (w1, 1'b0, 1'b0);
  wire w2; bufif0 g2 (w2, 1'b0, 1'b1);
  wire w3; bufif0 g3 (w3, 1'b0, 1'bx);
  wire w4; bufif0 g4 (w4, 1'b0, 1'bz);
  wire w5; bufif0 g5 (w5, 1'b1, 1'b0);
  wire w6; bufif0 g6 (w6, 1'b1, 1'b1);
  wire w7; bufif0 g7 (w7, 1'b1, 1'bx);
  wire w8; bufif0 g8 (w8, 1'b1, 1'bz);
  wire w9; bufif0 g9 (w9, 1'bx, 1'b0);
  wire w10; bufif0 g10 (w10, 1'bx, 1'b1);
  wire w11; bufif0 g11 (w11, 1'bx, 1'bx);
  wire w12; bufif0 g12 (w12, 1'bx, 1'bz);
  wire w13; bufif0 g13 (w13, 1'bz, 1'b0);
  wire w14; bufif0 g14 (w14, 1'bz, 1'b1);
  wire w15; bufif0 g15 (w15, 1'bz, 1'bx);
  wire w16; bufif0 g16 (w16, 1'bz, 1'bz);
  wire w17; bufif1 g17 (w17, 1'b0, 1'b0);
  wire w18; bufif1 g18 (w18, 1'b0, 1'b1);
  wire w19; bufif1 g19 (w19, 1'b0, 1'bx);
  wire w20; bufif1 g20 (w20, 1'b0, 1'bz);
  wire w21; bufif1 g21 (w21, 1'b1, 1'b0);
  wire w22; bufif1 g22 (w22, 1'b1, 1'b1);
  wire w23; bufif1 g23 (w23, 1'b1, 1'bx);
  wire w24; bufif1 g24 (w24, 1'b1, 1'bz);
  wire w25; bufif1 g25 (w25, 1'bx, 1'b0);
  wire w26; bufif1 g26 (w26, 1'bx, 1'b1);
  wire w27; bufif1 g27 (w27, 1'bx, 1'bx);
  wire w28; bufif1 g28 (w28, 1'bx, 1'bz);
  wire w29; bufif1 g29 (w29, 1'bz, 1'b0);
  wire w30; bufif1 g30 (w30, 1'bz, 1'b1);
  wire w31; bufif1 g31 (w31, 1'bz, 1'bx);
  wire w32; bufif1 g32 (w32, 1'bz, 1'bz);
  wire w33; notif0 g33 (w33, 1'b0, 1'b0);
  wire w34; notif0 g34 (w34, 1'b0, 1'b1);
  wire w35; notif0 g35 (w35, 1'b0, 1'bx);
  wire w36; notif0 g36 (w36, 1'b0, 1'bz);
  wire w37; notif0 g37 (w37, 1'b1, 1'b0);
  wire w38; notif0 g38 (w38, 1'b1, 1'b1);
  wire w39; notif0 g39 (w39, 1'b1, 1'bx);
  wire w40; notif0 g40 (w40, 1'b1, 1'bz);
  wire w41; notif0 g41 (w41, 1'bx, 1'b0);
  wire w42; notif0 g42 (w42, 1'bx, 1'b1);
  wire w43; notif0 g43 (w43, 1'bx, 1'bx);
  wire w44; notif0 g44 (w44, 1'bx, 1'bz);
  wire w45; notif0 g45 (w45, 1'bz, 1'b0);
  wire w46; notif0 g46 (w46, 1'bz, 1'b1);
  wire w47; notif0 g47 (w47, 1'bz, 1'bx);
  wire w48; notif0 g48 (w48, 1'bz, 1'bz);
  wire w49; notif1 g49 (w49, 1'b0, 1'b0);
  wire w50; notif1 g50 (w50, 1'b0, 1'b1);
  wire w51; notif1 g51 (w51, 1'b0, 1'bx);
  wire w52; notif1 g52 (w52, 1'b0, 1'bz);
  wire w53; notif1 g53 (w53, 1'b1, 1'b0);
  wire w54; notif1 g54 (w54, 1'b1, 1'b1);
  wire w55; notif1 g55 (w55, 1'b1, 1'bx);
  wire w56; notif1 g56 (w56, 1'b1, 1'bz);
  wire w57; notif1 g57 (w57, 1'bx, 1'b0);
  wire w58; notif1 g58 (w58, 1'bx, 1'b1);
  wire w59; notif1 g59 (w59, 1'bx, 1'bx);
  wire w60; notif1 g60 (w60, 1'bx, 1'bz);
  wire w61; notif1 g61 (w61, 1'bz, 1'b0);
  wire w62; notif1 g62 (w62, 1'bz, 1'b1);
  wire w63; notif1 g63 (w63, 1'bz, 1'bx);
  wire w64; notif1 g64 (w64, 1'bz, 1'bz);
  wire w65; nmos g65 (w65, 1'b0, 1'b0);
  wire w66; nmos g66 (w66, 1'b0, 1'b1);
  wire w67; nmos g67 (w67, 1'b0, 1'bx);
  wire w68; nmos g68 (w68, 1'b0, 1'bz);
  wire w69; nmos g69 (w69, 1'b1, 1'b0);
  wire w70; nmos g70 (w70, 1'b1, 1'b1);
  wire w71; nmos g71 (w71, 1'b1, 1'bx);
  wire w72; nmos g72 (w72, 1'b1, 1'bz);
  wire w73; nmos g73 (w73, 1'bx, 1'b0);
  wire w74; nmos g74 (w74, 1'bx, 1'b1);
  wire w75; nmos g75 (w75, 1'bx, 1'bx);
  wire w76; nmos g76 (w76, 1'bx, 1'bz);
  wire w77; nmos g77 (w77, 1'bz, 1'b0);
  wire w78; nmos g78 (w78, 1'bz, 1'b1);
  wire w79; nmos g79 (w79, 1'bz, 1'bx);
  wire w80; nmos g80 (w80, 1'bz, 1'bz);
  wire w81; pmos g81 (w81, 1'b0, 1'b0);
  wire w82; pmos g82 (w82, 1'b0, 1'b1);
  wire w83; pmos g83 (w83, 1'b0, 1'bx);
  wire w84; pmos g84 (w84, 1'b0, 1'bz);
  wire w85; pmos g85 (w85, 1'b1, 1'b0);
  wire w86; pmos g86 (w86, 1'b1, 1'b1);
  wire w87; pmos g87 (w87, 1'b1, 1'bx);
  wire w88; pmos g88 (w88, 1'b1, 1'bz);
  wire w89; pmos g89 (w89, 1'bx, 1'b0);
  wire w90; pmos g90 (w90, 1'bx, 1'b1);
  wire w91; pmos g91 (w91, 1'bx, 1'bx);
  wire w92; pmos g92 (w92, 1'bx, 1'bz);
  wire w93; pmos g93 (w93, 1'bz, 1'b0);
  wire w94; pmos g94 (w94, 1'bz, 1'b1);
  wire w95; pmos g95 (w95, 1'bz, 1'bx);
  wire w96; pmos g96 (w96, 1'bz, 1'bz);
  wire w97; rnmos g97 (w97, 1'b0, 1'b0);
  wire w98; rnmos g98 (w98, 1'b0, 1'b1);
  wire w99; rnmos g99 (w99, 1'b0, 1'bx);
  wire w100; rnmos g100 (w100, 1'b0, 1'bz);
  wire w101; rnmos g101 (w101, 1'b1, 1'b0);
  wire w102; rnmos g102 (w102, 1'b1, 1'b1);
  wire w103; rnmos g103 (w103, 1'b1, 1'bx);
  wire w104; rnmos g104 (w104, 1'b1, 1'bz);
  wire w105; rnmos g105 (w105, 1'bx, 1'b0);
  wire w106; rnmos g106 (w106, 1'bx, 1'b1);
  wire w107; rnmos g107 (w107, 1'bx, 1'bx);
  wire w108; rnmos g108 (w108, 1'bx, 1'bz);
  wire w109; rnmos g109 (w109, 1'bz, 1'b0);
  wire w110; rnmos g110 (w110, 1'bz, 1'b1);
  wire w111; rnmos g111 (w111, 1'bz, 1'bx);
  wire w112; rnmos g112 (w112, 1'bz, 1'bz);
  wire w113; rpmos g113 (w113, 1'b0, 1'b0);
  wire w114; rpmos g114 (w114, 1'b0, 1'b1);
  wire w115; rpmos g115 (w115, 1'b0, 1'bx);
  wire w116; rpmos g116 (w116, 1'b0, 1'bz);
  wire w117; rpmos g117 (w117, 1'b1, 1'b0);
  wire w118; rpmos g118 (w118, 1'b1, 1'b1);
  wire w119; rpmos g119 (w119, 1'b1, 1'bx);
  wire w120; rpmos g120 (w120, 1'b1, 1'bz);
  wire w121; rpmos g121 (w121, 1'bx, 1'b0);
  wire w122; rpmos g122 (w122, 1'bx, 1'b1);
  wire w123; rpmos g123 (w123, 1'bx, 1'bx);
  wire w124; rpmos g124 (w124, 1'bx, 1'bz);
  wire w125; rpmos g125 (w125, 1'bz, 1'b0);
  wire w126; rpmos g126 (w126, 1'bz, 1'b1);
  wire w127; rpmos g127 (w127, 1'bz, 1'bx);
  wire w128; rpmos g128 (w128, 1'bz, 1'bz);
  initial begin
    #1;
    `CHK("28.truth.bufif0-d0-c0", w1 === 1'b0)
    `CHK("28.truth.bufif0-d0-c1", w2 === 1'bz)
    `CHK("28.truth.bufif0-d0-cx", (w3 === 1'b0 || w3 === 1'bz || w3 === 1'bx))
    `CHK("28.truth.bufif0-d0-cz", (w4 === 1'b0 || w4 === 1'bz || w4 === 1'bx))
    `CHK("28.truth.bufif0-d1-c0", w5 === 1'b1)
    `CHK("28.truth.bufif0-d1-c1", w6 === 1'bz)
    `CHK("28.truth.bufif0-d1-cx", (w7 === 1'b1 || w7 === 1'bz || w7 === 1'bx))
    `CHK("28.truth.bufif0-d1-cz", (w8 === 1'b1 || w8 === 1'bz || w8 === 1'bx))
    `CHK("28.truth.bufif0-dx-c0", w9 === 1'bx)
    `CHK("28.truth.bufif0-dx-c1", w10 === 1'bz)
    `CHK("28.truth.bufif0-dx-cx", w11 === 1'bx)
    `CHK("28.truth.bufif0-dx-cz", w12 === 1'bx)
    `CHK("28.truth.bufif0-dz-c0", w13 === 1'bx)
    `CHK("28.truth.bufif0-dz-c1", w14 === 1'bz)
    `CHK("28.truth.bufif0-dz-cx", w15 === 1'bx)
    `CHK("28.truth.bufif0-dz-cz", w16 === 1'bx)
    `CHK("28.truth.bufif1-d0-c0", w17 === 1'bz)
    `CHK("28.truth.bufif1-d0-c1", w18 === 1'b0)
    `CHK("28.truth.bufif1-d0-cx", (w19 === 1'b0 || w19 === 1'bz || w19 === 1'bx))
    `CHK("28.truth.bufif1-d0-cz", (w20 === 1'b0 || w20 === 1'bz || w20 === 1'bx))
    `CHK("28.truth.bufif1-d1-c0", w21 === 1'bz)
    `CHK("28.truth.bufif1-d1-c1", w22 === 1'b1)
    `CHK("28.truth.bufif1-d1-cx", (w23 === 1'b1 || w23 === 1'bz || w23 === 1'bx))
    `CHK("28.truth.bufif1-d1-cz", (w24 === 1'b1 || w24 === 1'bz || w24 === 1'bx))
    `CHK("28.truth.bufif1-dx-c0", w25 === 1'bz)
    `CHK("28.truth.bufif1-dx-c1", w26 === 1'bx)
    `CHK("28.truth.bufif1-dx-cx", w27 === 1'bx)
    `CHK("28.truth.bufif1-dx-cz", w28 === 1'bx)
    `CHK("28.truth.bufif1-dz-c0", w29 === 1'bz)
    `CHK("28.truth.bufif1-dz-c1", w30 === 1'bx)
    `CHK("28.truth.bufif1-dz-cx", w31 === 1'bx)
    `CHK("28.truth.bufif1-dz-cz", w32 === 1'bx)
    `CHK("28.truth.notif0-d0-c0", w33 === 1'b1)
    `CHK("28.truth.notif0-d0-c1", w34 === 1'bz)
    `CHK("28.truth.notif0-d0-cx", (w35 === 1'b1 || w35 === 1'bz || w35 === 1'bx))
    `CHK("28.truth.notif0-d0-cz", (w36 === 1'b1 || w36 === 1'bz || w36 === 1'bx))
    `CHK("28.truth.notif0-d1-c0", w37 === 1'b0)
    `CHK("28.truth.notif0-d1-c1", w38 === 1'bz)
    `CHK("28.truth.notif0-d1-cx", (w39 === 1'b0 || w39 === 1'bz || w39 === 1'bx))
    `CHK("28.truth.notif0-d1-cz", (w40 === 1'b0 || w40 === 1'bz || w40 === 1'bx))
    `CHK("28.truth.notif0-dx-c0", w41 === 1'bx)
    `CHK("28.truth.notif0-dx-c1", w42 === 1'bz)
    `CHK("28.truth.notif0-dx-cx", w43 === 1'bx)
    `CHK("28.truth.notif0-dx-cz", w44 === 1'bx)
    `CHK("28.truth.notif0-dz-c0", w45 === 1'bx)
    `CHK("28.truth.notif0-dz-c1", w46 === 1'bz)
    `CHK("28.truth.notif0-dz-cx", w47 === 1'bx)
    `CHK("28.truth.notif0-dz-cz", w48 === 1'bx)
    `CHK("28.truth.notif1-d0-c0", w49 === 1'bz)
    `CHK("28.truth.notif1-d0-c1", w50 === 1'b1)
    `CHK("28.truth.notif1-d0-cx", (w51 === 1'b1 || w51 === 1'bz || w51 === 1'bx))
    `CHK("28.truth.notif1-d0-cz", (w52 === 1'b1 || w52 === 1'bz || w52 === 1'bx))
    `CHK("28.truth.notif1-d1-c0", w53 === 1'bz)
    `CHK("28.truth.notif1-d1-c1", w54 === 1'b0)
    `CHK("28.truth.notif1-d1-cx", (w55 === 1'b0 || w55 === 1'bz || w55 === 1'bx))
    `CHK("28.truth.notif1-d1-cz", (w56 === 1'b0 || w56 === 1'bz || w56 === 1'bx))
    `CHK("28.truth.notif1-dx-c0", w57 === 1'bz)
    `CHK("28.truth.notif1-dx-c1", w58 === 1'bx)
    `CHK("28.truth.notif1-dx-cx", w59 === 1'bx)
    `CHK("28.truth.notif1-dx-cz", w60 === 1'bx)
    `CHK("28.truth.notif1-dz-c0", w61 === 1'bz)
    `CHK("28.truth.notif1-dz-c1", w62 === 1'bx)
    `CHK("28.truth.notif1-dz-cx", w63 === 1'bx)
    `CHK("28.truth.notif1-dz-cz", w64 === 1'bx)
    `CHK("28.truth.nmos-d0-c0", w65 === 1'bz)
    `CHK("28.truth.nmos-d0-c1", w66 === 1'b0)
    `CHK("28.truth.nmos-d0-cx", (w67 === 1'b0 || w67 === 1'bz || w67 === 1'bx))
    `CHK("28.truth.nmos-d0-cz", (w68 === 1'b0 || w68 === 1'bz || w68 === 1'bx))
    `CHK("28.truth.nmos-d1-c0", w69 === 1'bz)
    `CHK("28.truth.nmos-d1-c1", w70 === 1'b1)
    `CHK("28.truth.nmos-d1-cx", (w71 === 1'b1 || w71 === 1'bz || w71 === 1'bx))
    `CHK("28.truth.nmos-d1-cz", (w72 === 1'b1 || w72 === 1'bz || w72 === 1'bx))
    `CHK("28.truth.nmos-dx-c0", w73 === 1'bz)
    `CHK("28.truth.nmos-dx-c1", w74 === 1'bx)
    `CHK("28.truth.nmos-dx-cx", w75 === 1'bx)
    `CHK("28.truth.nmos-dx-cz", w76 === 1'bx)
    `CHK("28.truth.nmos-dz-c0", w77 === 1'bz)
    `CHK("28.truth.nmos-dz-c1", w78 === 1'bz)
    `CHK("28.truth.nmos-dz-cx", w79 === 1'bz)
    `CHK("28.truth.nmos-dz-cz", w80 === 1'bz)
    `CHK("28.truth.pmos-d0-c0", w81 === 1'b0)
    `CHK("28.truth.pmos-d0-c1", w82 === 1'bz)
    `CHK("28.truth.pmos-d0-cx", (w83 === 1'b0 || w83 === 1'bz || w83 === 1'bx))
    `CHK("28.truth.pmos-d0-cz", (w84 === 1'b0 || w84 === 1'bz || w84 === 1'bx))
    `CHK("28.truth.pmos-d1-c0", w85 === 1'b1)
    `CHK("28.truth.pmos-d1-c1", w86 === 1'bz)
    `CHK("28.truth.pmos-d1-cx", (w87 === 1'b1 || w87 === 1'bz || w87 === 1'bx))
    `CHK("28.truth.pmos-d1-cz", (w88 === 1'b1 || w88 === 1'bz || w88 === 1'bx))
    `CHK("28.truth.pmos-dx-c0", w89 === 1'bx)
    `CHK("28.truth.pmos-dx-c1", w90 === 1'bz)
    `CHK("28.truth.pmos-dx-cx", w91 === 1'bx)
    `CHK("28.truth.pmos-dx-cz", w92 === 1'bx)
    `CHK("28.truth.pmos-dz-c0", w93 === 1'bz)
    `CHK("28.truth.pmos-dz-c1", w94 === 1'bz)
    `CHK("28.truth.pmos-dz-cx", w95 === 1'bz)
    `CHK("28.truth.pmos-dz-cz", w96 === 1'bz)
    `CHK("28.truth.rnmos-d0-c0", w97 === 1'bz)
    `CHK("28.truth.rnmos-d0-c1", w98 === 1'b0)
    `CHK("28.truth.rnmos-d0-cx", (w99 === 1'b0 || w99 === 1'bz || w99 === 1'bx))
    `CHK("28.truth.rnmos-d0-cz", (w100 === 1'b0 || w100 === 1'bz || w100 === 1'bx))
    `CHK("28.truth.rnmos-d1-c0", w101 === 1'bz)
    `CHK("28.truth.rnmos-d1-c1", w102 === 1'b1)
    `CHK("28.truth.rnmos-d1-cx", (w103 === 1'b1 || w103 === 1'bz || w103 === 1'bx))
    `CHK("28.truth.rnmos-d1-cz", (w104 === 1'b1 || w104 === 1'bz || w104 === 1'bx))
    `CHK("28.truth.rnmos-dx-c0", w105 === 1'bz)
    `CHK("28.truth.rnmos-dx-c1", w106 === 1'bx)
    `CHK("28.truth.rnmos-dx-cx", w107 === 1'bx)
    `CHK("28.truth.rnmos-dx-cz", w108 === 1'bx)
    `CHK("28.truth.rnmos-dz-c0", w109 === 1'bz)
    `CHK("28.truth.rnmos-dz-c1", w110 === 1'bz)
    `CHK("28.truth.rnmos-dz-cx", w111 === 1'bz)
    `CHK("28.truth.rnmos-dz-cz", w112 === 1'bz)
    `CHK("28.truth.rpmos-d0-c0", w113 === 1'b0)
    `CHK("28.truth.rpmos-d0-c1", w114 === 1'bz)
    `CHK("28.truth.rpmos-d0-cx", (w115 === 1'b0 || w115 === 1'bz || w115 === 1'bx))
    `CHK("28.truth.rpmos-d0-cz", (w116 === 1'b0 || w116 === 1'bz || w116 === 1'bx))
    `CHK("28.truth.rpmos-d1-c0", w117 === 1'b1)
    `CHK("28.truth.rpmos-d1-c1", w118 === 1'bz)
    `CHK("28.truth.rpmos-d1-cx", (w119 === 1'b1 || w119 === 1'bz || w119 === 1'bx))
    `CHK("28.truth.rpmos-d1-cz", (w120 === 1'b1 || w120 === 1'bz || w120 === 1'bx))
    `CHK("28.truth.rpmos-dx-c0", w121 === 1'bx)
    `CHK("28.truth.rpmos-dx-c1", w122 === 1'bz)
    `CHK("28.truth.rpmos-dx-cx", w123 === 1'bx)
    `CHK("28.truth.rpmos-dx-cz", w124 === 1'bx)
    `CHK("28.truth.rpmos-dz-c0", w125 === 1'bz)
    `CHK("28.truth.rpmos-dz-c1", w126 === 1'bz)
    `CHK("28.truth.rpmos-dz-cx", w127 === 1'bz)
    `CHK("28.truth.rpmos-dz-cz", w128 === 1'bz)
    $finish;
  end
endmodule
