// A unit with a constant that has X or Z bits keeps a fast (integer) body: reaching an operation that uses the constant leaves
// for the four-state body (which redoes the unit and evaluates the constant, LRM 4.3, 11.4); a run that does not reach it never
// sees X. Covers `case` defaults and `?:` arms with X, `z` constants, an X constant as an operand of a comparison, a mask, a
// concatenation and an `inside` set, and X inputs at every position, in combinational and clocked units.
module tb;
  reg clk = 0;
  reg [3:0] cnt = 0;
  reg [3:0] a = 0, b = 4'h9;
  reg [1:0] sel = 0;
  reg en = 1;
  // case default 'x: sel 3 reaches the default, a and b X-valued at some cycles
  logic [3:0] c1;
  always_comb begin
    case (sel)
      2'd0: c1 = a;
      2'd1: c1 = b;
      2'd2: c1 = a ^ b;
      default: c1 = 'x;
    endcase
  end
  // ?: with an X arm, selected and not
  wire [3:0] m1 = en ? a + b : 4'bx;
  wire [3:0] m2 = (sel == 2'd2) ? 4'bz : b;
  // an if/else storing z
  logic [3:0] z1;
  always_comb begin
    z1 = a;
    if (sel[1] & ~en) z1 = 4'bzzzz;
  end
  // an X constant as an operand
  wire eq1 = (a == 4'b1x01);
  wire ceq = (a === 4'b1x01);
  wire [3:0] mk = a & 4'bx0x1;
  wire [3:0] orx = b | 4'b1xx0;
  wire [5:0] cat = {a, 2'bx1};
  // every run reaches the X constant: no fast body
  wire [3:0] ux = a | 4'bx;
  wire we = (a ==? 4'b1x01);
  wire wn = (b !=? 4'bx0x1);
  wire cn = (b !== 4'bxx01);
  wire in1 = a inside {4'd1, 4'd2, 4'bx011};
  wire in2 = b inside {4'd3, 4'b1xx1};
  // a branch that is only sometimes reached, with a store before it
  logic [3:0] p1, p2;
  always_comb begin
    p1 = a + 4'd1;
    if (b == 4'hF) p2 = 4'bxxxx;
    else p2 = p1 ^ b;
  end
  // $time is four-state typed but always known
  wire [7:0] tm = $time;
  // a clocked unit that stores X on some cycles (a RAM read port with an X default)
  reg [3:0] mem [0:7];
  reg [3:0] rd;
  reg [3:0] r2;
  reg [3:0] r3;
  reg [7:0] tr;
  initial for (int i = 0; i < 8; i++) mem[i] = 4'(i * 5 + 3);
  always_ff @(posedge clk) begin
    rd <= en ? mem[cnt[2:0]] : {4{1'bx}};
    if (sel == 2'd3) r2 <= 4'bx; else r2 <= a;
    case (cnt[1:0])
      2'd0: r3 <= b;
      2'd1: r3 <= 4'bz;
      default: r3 <= a;
    endcase
    mem[cnt[2:0]] <= a ^ b;
  end
  always_ff @(posedge clk) tr <= $time;
  // flops of the combinational values
  reg [3:0] q1, q2, q3, qz, qp1, qp2;
  reg [3:0] qux;
  reg qe, qc, qi1, qi2, qwe, qwn, qcn;
  reg [3:0] qm, qo;
  reg [5:0] qcat;
  reg [7:0] qt;
  always_ff @(posedge clk) begin
    q1 <= c1; q2 <= m1; q3 <= m2; qz <= z1; qe <= eq1; qc <= ceq; qm <= mk; qo <= orx; qcat <= cat;
    qux <= ux; qwe <= we; qwn <= wn; qcn <= cn; qi1 <= in1; qi2 <= in2; qp1 <= p1; qp2 <= p2; qt <= tm;
  end
  // a unit with a system task whose condition compares with an X constant (the assertion pattern of BaseJump STL)
  always_ff @(posedge clk) if (!(a === 4'bx) && !(b !== 4'bx01x) || (cnt == 4'd2 && a !== 4'bx)) $display("chk cnt=%0d", cnt);
  always #5 clk = ~clk;
  always_ff @(posedge clk) begin
    cnt <= cnt + 4'd1;
    sel <= cnt[3:2];
    en <= !(cnt == 4'd5 || cnt == 4'd6);
    // X and Z inputs at some cycles, known otherwise
    a <= (cnt == 4'd3) ? 4'b1x01 : (cnt == 4'd9) ? 4'bxxxx : (cnt == 4'd12) ? 4'b0z1x : {cnt[2:0], cnt[3]} ^ 4'd6;
    b <= (cnt == 4'd7) ? 4'bx : (cnt == 4'd10) ? 4'hF : cnt + 4'd9;
  end
  initial begin
    repeat (80) begin
      #10 $display("t=%0t cnt=%0d sel=%0d en=%b a=%b b=%b | %b %b %b %b | %b %b %b %b %b %b %b | %b %b %b | %b %b %b %b", $time, cnt, sel, en, a, b,
        c1, m1, m2, z1, eq1, ceq, mk, orx, cat, in1, in2, p1, p2, tm, rd, r2, r3, tr);
      #0 $display("   q=%b %b %b %b %b %b %b %b %b %b %b %b %b %b %b %b %b %b", q1, q2, q3, qz, qe, qc, qm, qo, qcat, qi1, qi2, qp1, qp2, qt, qwe, qwn, qcn, qux);
    end
    $finish;
  end
endmodule
