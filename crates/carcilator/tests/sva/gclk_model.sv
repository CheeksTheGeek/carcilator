// (The Verilator-only `$past_gclk` and `$future_gclk` are one bit wide in slang, so they are
// applied to one-bit values here.)
// Global clocking: `$past_gclk`, `$rose_gclk`, `$fell_gclk`, `$stable_gclk`, `$changed_gclk` look
// one global tick back; `$rising_gclk`, `$falling_gclk`, `$steady_gclk`, `$changing_gclk` and
// `$future_gclk` look at the next tick, so the expression is evaluated one tick late (IEEE
// 1800-2023 16.9.4). Random stimulus against a history model.
module t;
  logic clk = 0;
  always #5 clk = ~clk;
  global clocking @(posedge clk);
  endclocking
  int cyc = 0;
  reg [63:0] crc = 64'h5aef0c8dd70a4497;
  wire a = crc[0];
  wire [2:0] v = crc[6:4];
  wire w = crc[9];
  int f_rose = 0, f_fell = 0, f_stable = 0, f_changed = 0, f_past = 0;
  int f_rising = 0, f_falling = 0, f_steady = 0, f_changing = 0, f_future = 0;
  int m_rose = 0, m_fell = 0, m_stable = 0, m_changed = 0, m_past = 0;
  int m_rising = 0, m_falling = 0, m_steady = 0, m_changing = 0, m_future = 0;

  assert property (@(posedge clk) !$rose_gclk(a)) else f_rose++;
  assert property (@(posedge clk) !$fell_gclk(a)) else f_fell++;
  assert property (@(posedge clk) $stable_gclk(v)) else f_stable++;
  assert property (@(posedge clk) !$changed_gclk(v)) else f_changed++;
  assert property (@(posedge clk) !$past_gclk(a)) else f_past++;
  assert property (@(posedge clk) !$rising_gclk(a)) else f_rising++;
  assert property (@(posedge clk) !$falling_gclk(a)) else f_falling++;
  assert property (@(posedge clk) $steady_gclk(a)) else f_steady++;
  assert property (@(posedge clk) !$changing_gclk(a)) else f_changing++;
  assert property (@(posedge clk) $future_gclk(a) != (a ^ w)) else f_future++;

  logic pa = 0, pw = 0;
  logic [2:0] pv = 0;
  always @(posedge clk) begin
    // `pa`/`pv` are the values one tick ago; the future functions are evaluated a tick late, so
    // the model compares the previous tick with the current one.
    begin
      if (!pa && a) m_rose++;
      if (pa && !a) m_fell++;
      if (pv != v) m_stable++;
      if (pv != v) m_changed++;
      if (pa) m_past++;
      if (!pa && a) m_rising++;
      if (pa && !a) m_falling++;
      if (pa != a) m_steady++;
      if (pa != a) m_changing++;
      if (a == (pa ^ pw)) m_future++;
    end
    pa <= a;
    pw <= w;
    pv <= v;
    crc <= {crc[62:0], crc[63] ^ crc[2] ^ crc[0]};
    cyc <= cyc + 1;
  end

  always @(negedge clk) begin
    if (cyc == 200) begin
      if (f_rose != m_rose || f_fell != m_fell || f_stable != m_stable || f_changed != m_changed ||
          f_past != m_past || f_rising != m_rising || f_falling != m_falling ||
          f_steady != m_steady || f_changing != m_changing || f_future != m_future ||
          m_rose == 0 || m_fell == 0 || m_stable == 0 || m_past == 0 || m_future == 0)
        $display("FAIL gclk rose %0d/%0d fell %0d/%0d stable %0d/%0d changed %0d/%0d past %0d/%0d rising %0d/%0d falling %0d/%0d steady %0d/%0d changing %0d/%0d future %0d/%0d",
                 f_rose, m_rose, f_fell, m_fell, f_stable, m_stable, f_changed, m_changed, f_past,
                 m_past, f_rising, m_rising, f_falling, m_falling, f_steady, m_steady, f_changing,
                 m_changing, f_future, m_future);
      else $display("PASS");
      $finish;
    end
  end
endmodule
