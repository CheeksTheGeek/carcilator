// Four-state nets (an undriven pad = Z, a partly-Z bus, copies of
// them through continuous assigns) read by clocked and level-sensitive blocks that store only
// two-state registers, as the JTAG/TAP machines of the XuanTie cores do. Nothing event-driven
// touches the nets, so every process of the design except the clock generator and the
// stimulus runs in the static partition over two-plane values. The output is the two-state
// registers, which must equal the interpreter's.
module tb;
  reg tclk = 0;
  reg trst_b = 0;
  reg tms_drv = 0, tms_en = 0;
  wire tms = tms_en ? tms_drv : 1'bz;
  wire tms_c;
  assign tms_c = tms;
  wire tms_cc = tms_c;
  reg d1 = 0, d2 = 1, e1 = 0, e2 = 0;
  wire tdi;
  assign tdi = e1 ? d1 : e2 ? d2 : 1'bz;
  wire tdi_c = tdi;
  reg [7:0] bus_drv = 8'h5a;
  reg [3:0] bus_en = 4'hf;
  wire [7:0] bus;
  assign bus = {bus_en[1] ? bus_drv[7:4] : 4'bzzzz, bus_en[0] ? bus_drv[3:0] : 4'bzzzz};
  wire [7:0] bus_c = bus;
  wire [7:0] bus_x = bus_c ^ 8'h0f;
  wire pz;
  assign pz = 1'bz;
  wire und;
  wire und_c = und;
  reg [3:0] st = 0;
  reg [3:0] nxt = 0;
  reg [7:0] shift = 0, acc = 0;
  reg [15:0] mix = 0;
  reg seen_x = 0, seen_z = 0;
  reg [2:0] idx = 0;
  reg r_eq = 0, r_ne = 0, r_ceq = 0, r_cz = 0, r_log = 0, r_mux = 0;
  reg [3:0] r_red = 0;
  reg [7:0] r_sel = 0;
  integer t;
  always #5 tclk = ~tclk;
  // next state, level sensitive on the four-state copy
  always @(st or tms_cc or tdi_c) begin
    case (st)
      4'h0: nxt = tms_cc ? 4'h1 : 4'h0;
      4'h1: nxt = (tms_cc === 1'bx) ? 4'h9 : tms_cc ? 4'h2 : 4'h3;
      4'h2: nxt = (tms_cc === 1'bz) ? 4'h8 : 4'h4;
      4'h3: nxt = tms_cc ? 4'h5 : 4'h6;
      4'h4, 4'h5: nxt = {2'b0, tms_cc, ~tms_cc};
      4'h6: nxt = tdi_c ? st + 4'd1 : st - 4'd1;
      default: nxt = 4'h0;
    endcase
  end
  // state register with an asynchronous reset
  always @(posedge tclk or negedge trst_b)
    if (!trst_b) st <= 4'h0;
    else st <= nxt;
  // data path on the partly-Z bus and the pads
  always @(posedge tclk)
    if (trst_b) begin
      shift <= {shift[6:0], tms_c};
      acc <= (bus_c == 8'h5a) ? acc + 8'd1 : (bus_c[3:0] > 4'd7) ? acc - 8'd3 : acc ^ bus_c;
      mix <= {bus_c, shift} + {8'h0, bus_x} - {st, 4'h0, shift[3:0]};
      idx <= idx + 3'd1 + {2'b0, tdi_c};
      r_eq <= (tms_cc == 1'b1);
      r_ne <= (tdi_c != 1'b0);
      r_ceq <= (bus_c === 8'h5a);
      r_cz <= (pz === 1'bz) && (und_c === 1'bz);
      r_log <= tms_cc && tdi_c || !bus_c[idx];
      r_mux <= tms_cc ? tdi_c : bus_c[7];
      r_red <= {&bus_c, |bus_c, ^bus_c, ~^bus_x};
      r_sel <= bus_c >> idx;
    end
  // casez / X detection, level sensitive
  always @(bus_c or tms_c or idx) begin
    seen_x = 1'b0;
    seen_z = 1'b0;
    casez (bus_c)
      8'b1???_0000: seen_x = 1'b1;
      8'b0100_zzzz: seen_z = 1'b1;
      8'h5a: seen_x = 1'b0;
      default: seen_z = tms_c && bus_c[idx];
    endcase
  end
  initial begin
    #12 trst_b = 1;
    for (t = 0; t < 90; t = t + 1) begin
      @(negedge tclk);
      tms_en = t[0] | t[3];
      tms_drv = t[1] ^ t[2];
      e1 = t[4]; e2 = t[5]; d1 = t[0]; d2 = ~t[1];
      bus_en = t[5:2];
      bus_drv = t[7:0] * 8'd29 + 8'd7;
      if (t == 50) trst_b = 0;
      if (t == 53) trst_b = 1;
      #1 $display("t=%0d st=%h nxt=%h shift=%b acc=%h idx=%0d mix=%h x=%b z=%b eq=%b ne=%b ceq=%b cz=%b log=%b mux=%b red=%b sel=%h", t, st, nxt, shift, acc, idx, mix, seen_x, seen_z, r_eq, r_ne, r_ceq, r_cz, r_log, r_mux, r_red, r_sel);
    end
    $finish;
  end
endmodule
