// Functions with four-state arguments, results and locals are called from static units (VeeR-EL2's PMP
// checks are 57 such units). A function local starts as X (LRM 6.8, 13.4): `uninit` returns X for an odd
// argument, `perm` leaves `result` unassigned in its `default` arm. Packed-struct arguments, a loop, a
// `unique case`, a function of a package and calls on unknown arguments are all here;
// the static count must equal `--two-state`'s and the output the interpreter's.
package pk;
  function automatic logic [3:0] mask(logic [3:0] x);
    return x & 4'b1010;
  endfunction
endpackage

typedef struct packed { logic lock; logic read; logic write; logic execute; } cfg_t;

module tb;
  reg clk = 0;
  reg [2:0] cnt = 0;
  cfg_t cfg;            // never reset: X until the clock writes it
  reg [1:0] typ = 0;
  reg priv = 0;
  reg [7:0] a;          // X until written
  reg [7:0] b = 8'h35;

  function automatic logic perm(cfg_t c, logic [1:0] t, logic p);
    logic result;
    if (!c.read && c.write) begin
      unique case ({c.lock, c.execute})
        2'b00: result = (t == 2'd0) | ((t == 2'd1) & ~p);
        2'b01: result = (t == 2'd0) | (t == 2'd1);
        2'b10: result = (t == 2'd2);
        2'b11: result = (t == 2'd2) | ((t == 2'd0) & ~p);
        default: ;
      endcase
    end else begin
      result = c.read & p;
    end
    return result;
  endfunction

  function automatic logic [7:0] mulx(logic [7:0] x, logic [7:0] y);
    logic [7:0] acc;
    acc = 8'd0;
    for (int i = 0; i < 8; i++) if (x[i]) acc = acc ^ (y << i);
    return acc;
  endfunction

  function automatic logic [3:0] uninit(logic [3:0] x);
    logic [3:0] r;
    if (x[0]) r = x;
    return r;
  endfunction

  function automatic logic [3:0] hi_or(logic [7:0] x, logic [3:0] k);
    logic [3:0] t;
    t[3:2] = x[7:6];
    t[1:0] = k[1:0];
    return t | pk::mask(k);
  endfunction


  wire w_perm = perm(cfg, typ, priv);
  wire [7:0] w_mul = mulx(a, b);
  wire [3:0] w_un = uninit(a[3:0]);
  wire [3:0] w_hi = hi_or(a, b[3:0]);

  reg [7:0] r_mul;
  reg r_perm;
  reg [3:0] r_un, r_hi;
  always #5 clk = ~clk;
  always @(posedge clk) begin
    cnt <= cnt + 3'd1;
    typ <= typ + 2'd1;
    priv <= ~priv;
    r_mul <= w_mul;
    r_perm <= w_perm;
    r_un <= w_un;
    r_hi <= w_hi;
    if (cnt == 3'd2) cfg <= 4'b0100 | {1'b0, cnt[0], 2'b00};
    if (cnt == 3'd3) cfg <= {1'b1, 1'b0, 1'b1, 1'b1};
    if (cnt == 3'd4) cfg <= {cnt[0], 3'bx01};
    if (cnt == 3'd5) cfg <= 4'b0010;
    if (cnt == 3'd1) a <= 8'hA7;
    if (cnt == 3'd6) a <= {a[7:4], 4'bzz1x};
    if (cnt == 3'd7) a <= 8'h5C;
  end
  initial begin
    repeat (26) begin
      #10 $display("t=%0t perm=%b mul=%b un=%b hi=%b | %b %b %b %b", $time, w_perm, w_mul, w_un, w_hi,
                   r_perm, r_mul, r_un, r_hi);
    end
    $finish;
  end
endmodule
