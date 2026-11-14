// Lane v9-tbkern: the event-kernel testbench path. A four-state clock generator, event-driven processes (a timing control in
// a branch keeps them out of the static schedule) waiting on `posedge`/`negedge`/any change of four-state variables that
// pass through X and Z: the waiters are told from the packed planes and a change that is not their edge is dismissed from
// the cell's list alone.
module xtbkern;
  reg clk = 0;
  reg rst_b = 1;
  reg fl;
  reg [3:0] v;
  integer cyc = 0;
  integer pe = 0, ne = 0, ch = 0, ck = 0, cn = 0;
  integer sig = 0, sigv = 0;

  always #5 clk = ~clk;

  // static units read the clock, the reset, the flag and the nibble (their planes are fields of the static state)
  reg [3:0] sh;
  reg [3:0] mix;
  always @(posedge clk or negedge rst_b) begin
    if (!rst_b) sh <= 4'b0;
    else sh <= {sh[2:0], fl};
  end
  always @(*) mix = v ^ sh;

  initial begin
    #100 rst_b = 0;
    #100 rst_b = 1;
  end

  // like the retire process of a core testbench: both edges of two variables, a delay on a path never taken
  always @(posedge clk or negedge rst_b) begin
    if (!rst_b) cyc <= 0;
    else begin
      cyc <= cyc + 1;
      if (cyc == 100000) #1 cyc <= 0;
    end
  end

  // each edge kind of a flag that moves through X and Z
  always @(posedge fl) begin
    pe = pe + 1;
    sig = sig * 3 + 1;
    if (pe == 100000) #1 pe = 0;
  end
  always @(negedge fl) begin
    ne = ne + 1;
    sig = sig * 3 + 2;
    if (ne == 100000) #1 ne = 0;
  end
  always @(fl) begin
    ch = ch + 1;
    if (ch == 100000) #1 ch = 0;
  end
  // waiters on the clock itself, seen from both edges
  always @(posedge clk) begin
    ck = ck + 1;
    if (ck == 100000) #1 ck = 0;
  end
  always @(negedge clk) begin
    cn = cn + 1;
    if (cn == 100000) #1 cn = 0;
  end
  always @(v) begin
    sigv = sigv * 5 + 1;
    if (sigv == 100000) #1 sigv = 0;
  end

  initial begin
    fl = 0;
    v = 4'b0001;
    #12 fl = 1;
    #10 fl = 1'bx;
    v = 4'bxx01;
    #10 fl = 0;
    #10 fl = 1'bz;
    v = 4'b0001;
    #10 fl = 1;
    #10 fl = 1'bx;
    #10 fl = 1;
    #10 fl = 0;
    #10 fl = 1;
    #10 fl = 1;
    #10 fl = 0;
    #5 fl = 1'bz;
    #5 fl = 1'bx;
    #5 fl = 0;
    #5 fl = 1;
    #400;
    $display("pe=%0d ne=%0d ch=%0d ck=%0d cn=%0d cyc=%0d sig=%0d sigv=%0d fl=%b v=%b sh=%b mix=%b", pe, ne, ch, ck, cn, cyc, sig, sigv, fl, v, sh, mix);
    $finish;
  end
endmodule
