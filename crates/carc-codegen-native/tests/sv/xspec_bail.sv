// A combinational unit whose inputs are known runs its fast (integer) body; an operation that would create X
// (a part select or an array index outside its operand, a division by zero: LRM 11.5.1, 7.4.6, 11.4.2) leaves
// for the four-state body, which redoes the unit from its start (the stores the fast body made are written
// again). `a1` and `a2` are stored before `a3` meets an index past the array.
module tb;
  reg clk = 0;
  reg [3:0] idx = 0;
  reg [7:0] v = 8'hA5;
  reg [3:0] dv = 0;
  logic [3:0] tab [0:5];
  wire [3:0] p = v[idx +: 4];
  wire [3:0] t = tab[idx];
  wire [7:0] q = 8'd100 / {4'b0, dv};
  logic [3:0] a1, a2, a3;
  always_comb begin
    a1 = v[idx +: 4];
    a2 = a1 ^ 4'h5;
    a3 = tab[idx] + 4'd1;
  end
  // `acc` is stored whole before the loop reads and stores it again: the unit can be redone after a bail
  logic [7:0] acc;
  always_comb begin
    acc[7:0] = 8'h0;
    for (int j = 0; j < 3; j++) acc |= {4'b0, v[idx + j +: 4]};
  end
  reg [3:0] rp, rt, r1, r2, r3;
  reg [7:0] racc;
  reg [7:0] rq;
  always #5 clk = ~clk;
  always @(posedge clk) begin
    for (int i = 0; i < 6; i++) tab[i] <= 4'(i * 3 + 1);
    idx <= idx + 4'd1;
    dv <= dv + 4'd1;
    v <= {v[6:0], v[7]};
    rp <= p;
    rt <= t;
    rq <= q;
    racc <= acc;
    r1 <= a1;
    r2 <= a2;
    r3 <= a3;
  end
  initial begin
    repeat (40) begin
      #10 $display("t=%0t idx=%0d dv=%0d p=%b t=%b q=%b a=%b %b %b acc=%b | %b %b %b %b %b %b %b", $time, idx, dv, p, t, q, a1, a2, a3, acc, rp, rt, rq, r1, r2, r3, racc);
    end
    $finish;
  end
endmodule
