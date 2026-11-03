// Four-state values reaching two-state logic, as in the JTAG/TAP machines of the XuanTie cores:
// a pad that nobody drives (Z), one two drivers fight over (X) and a bus that is partly Z feed
// clocked and level-sensitive blocks with `if`, `case`, `casez`, `===`, selects with an unknown
// index, concatenation, shifts, comparison, `?:` and `&&`/`||`. The blocks run through the
// four-state typed path (or the general one); the output must equal the interpreter's.
module tb;
  reg tclk = 0;
  reg trst_b = 0;
  reg tms_drv = 0, tms_en = 0;
  wire tms = tms_en ? tms_drv : 1'bz;
  reg d1 = 0, d2 = 1, e1 = 0, e2 = 0;
  wire tdi;
  assign tdi = e1 ? d1 : 1'bz;
  assign tdi = e2 ? d2 : 1'bz;
  reg [7:0] bus_drv = 8'h5a;
  reg [3:0] bus_en = 4'hf;
  wire [7:0] bus;
  assign bus[3:0] = bus_en[0] ? bus_drv[3:0] : 4'bzzzz;
  assign bus[7:4] = bus_en[1] ? bus_drv[7:4] : 4'bzzzz;
  reg [3:0] st = 0;
  reg [7:0] shift = 0, acc = 0;
  reg [15:0] mix = 0;
  reg seen_x = 0, seen_z = 0;
  reg [2:0] idx = 0;
  // two-state logic that keeps a static plan
  reg [7:0] cnt = 0;
  wire [7:0] cnt2 = cnt ^ 8'h3c;
  always @(posedge tclk) cnt <= cnt + 8'd3;
  integer t;
  always #5 tclk = ~tclk;
  // state machine on the pad value
  always @(posedge tclk or negedge trst_b)
    if (!trst_b) st <= 4'h0;
    else case (st)
      4'h0: st <= tms ? 4'h1 : 4'h0;
      4'h1: st <= (tms === 1'bx) ? 4'h9 : tms ? 4'h2 : 4'h3;
      4'h2: st <= (tms === 1'bz) ? 4'h8 : 4'h4;
      4'h3: st <= tms ? 4'h5 : 4'h6;
      4'h4, 4'h5: st <= {2'b0, tms, ~tms};
      4'h6: st <= tms ? st + 4'd1 : st - 4'd1;
      default: st <= 4'h0;
    endcase
  // data path on the partly-Z bus
  always @(posedge tclk)
    if (trst_b) begin
      shift <= {shift[6:0], tms};
      acc <= (bus == 8'h5a) ? acc + 8'd1 : (bus[3:0] > 4'd7) ? acc - 8'd3 : acc ^ bus;
      mix <= {bus, shift} + {8'h0, bus} - {st, 4'h0, shift[3:0]};
      idx <= idx + 3'd1 + {2'b0, tdi};
    end
  // casez / X detection, level sensitive
  always @(bus or tms or idx) begin
    seen_x = 1'b0;
    seen_z = 1'b0;
    casez (bus)
      8'b1???_0000: seen_x = 1'b1;
      8'b0100_zzzz: seen_z = 1'b1;
      8'h5a: seen_x = 1'b0;
      default: seen_z = tms && bus[idx];
    endcase
  end
  initial begin
    #12 trst_b = 1;
    for (t = 0; t < 70; t = t + 1) begin
      @(negedge tclk);
      tms_en = t[0] | t[3];
      tms_drv = t[1] ^ t[2];
      e1 = t[4]; e2 = t[5]; d1 = t[0]; d2 = ~t[1];
      bus_en = t[5:2];
      bus_drv = t[7:0] * 8'd29 + 8'd7;
      if (t == 50) trst_b = 0;
      if (t == 53) trst_b = 1;
      #1 $display("t=%0d tms=%b tdi=%b bus=%b st=%h shift=%b acc=%h idx=%0d mix=%h x=%b z=%b c=%h", t, tms, tdi, bus, st, shift, acc, idx, mix, seen_x, seen_z, cnt2);
    end
    $finish;
  end
endmodule
