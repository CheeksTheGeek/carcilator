// Property operators against behavioural models: if/else, case, until, accept_on / reject_on
// and nexttime.
module t;
  logic clk = 0;
  always #5 clk = ~clk;
  int cyc = 0;
  reg [63:0] crc = 64'h5aef0c8dd70a4497;
  wire a = crc[0], b = crc[3], c = crc[7], d = crc[12];
  wire [1:0] sel = crc[9:8];
  int f_dcase = 0;
  int f_if = 0, f_case = 0, f_until = 0, f_acc = 0, f_rej = 0, f_next = 0;
  int e_if = 0, e_case = 0, e_until = 0, e_acc = 0, e_rej = 0, e_next = 0;

  assert property (@(posedge clk) if (c) a else b) else f_if++;
  assert property (@(posedge clk) case (sel) 2'd0: a; 2'd1: b; 2'd2: c; default: d; endcase)
    else f_case++;
  // The default item written first is still the default (the others are searched in order).
  assert property (@(posedge clk) case (sel) default: d; 2'd0: a; 2'd1: b; 2'd2: c; endcase)
    else f_dcase++;
  assert property (@(posedge clk) a until b) else f_until++;
  assert property (@(posedge clk) accept_on (c) a) else f_acc++;
  assert property (@(posedge clk) reject_on (c) a) else f_rej++;
  assert property (@(posedge clk) nexttime [2] a) else f_next++;

  bit [7:0] ha;
  int live = 0;   // `a until b`: attempts waiting for b
  always @(posedge clk) begin
    if (c ? !a : !b) e_if++;
    if (!(sel == 0 ? a : sel == 1 ? b : sel == 2 ? c : d)) e_case++;
    // a until b: attempts are alive until b; a failure needs !a && !b.
    // Every tick starts an attempt; all the live ones resolve together, and each failing attempt is
    // reported on its own (16.14.1).
    live++;
    if (b) live = 0;
    else if (!a) begin e_until += live; live = 0; end
    ha = {ha[6:0], a};
    if (!a && !c) e_acc++;
    if (c || !a) e_rej++;
    // nexttime[2] a: the attempt of two ticks ago needs a now.
    if (cyc >= 2 && !a) e_next++;
    crc <= {crc[62:0], crc[63] ^ crc[2] ^ crc[0]};
    cyc <= cyc + 1;
  end

  always @(negedge clk) begin
    if (cyc == 150) begin
      if (f_dcase != e_case || f_if != e_if || f_case != e_case || f_until != e_until || f_acc != e_acc ||
          f_rej != e_rej || f_next != e_next || f_if == 0 || f_case == 0 || f_acc == 0)
        $display("FAIL if %0d/%0d case %0d/%0d until %0d/%0d acc %0d/%0d rej %0d/%0d next %0d/%0d",
                 f_if, e_if, f_case, e_case, f_until, e_until, f_acc, e_acc, f_rej, e_rej,
                 f_next, e_next);
      else $display("PASS");
      $finish;
    end
  end
endmodule
