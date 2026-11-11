// Dynamic processes over four-state values: calls, waits, events, loops, branches on X (LRM 12.4),
// division by X and by zero (LRM 11.4.2), display of unknown values (LRM 21.2).
module top;
  logic clk = 0;
  logic [31:0] cnt, acc, d, z;
  logic [7:0] b8;
  logic [15:0] h;
  logic [63:0] q;
  logic [99:0] wide;
  logic ok;
  integer i, hits;
  logic [31:0] mem [0:7];

  function automatic logic [31:0] f(input logic [31:0] x, input logic [7:0] y);
    f = (x % y) + {24'b0, y};
  endfunction
  function automatic logic [7:0] g(input logic [7:0] x);
    if (x) g = x + 8'd1; else g = 8'hee;
  endfunction
  task automatic t(input logic [31:0] x, output logic [31:0] o);
    #1 o = x / 32'd0;
  endtask

  always #5 clk = ~clk;
  always @(posedge clk) begin
    cnt <= cnt + 32'd1;
    if (cnt % 32'd3 == 32'd0) hits = hits + 1;
    if (cnt === 32'bx) $display("cnt is x");
  end

  initial begin
    cnt = 0; acc = 0; hits = 0; b8 = 8'd0; d = 32'hx; z = 32'hz; h = 16'h00x0; q = 64'hxxxx_0000_ffff_zzzz;
    wide = {100{1'bx}};
    #1;
    $display("f %h %h", f(32'd100, 8'd7), f(32'd100, b8));
    $display("g %h %h %h", g(8'd0), g(8'hx), g(8'd5));
    t(32'd5, acc); $display("t %b", acc);
    acc = d + 1; $display("dx %b", acc);
    acc = 32'd10 % d; $display("modx %b", acc);
    acc = d / 32'd2; $display("divx %b", acc);
    acc = z & 32'hffff; $display("z %b", acc);
    ok = (d == d); $display("ok %b", ok);
    ok = (d === d); $display("oke %b", ok);
    if (d) $display("then"); else $display("else");
    if (z) $display("then z"); else $display("else z");
    for (i = 0; i < 4; i = i + 1) if (h[i]) hits = hits + 10;
    $display("hits %0d", hits);
    while (d) begin $display("never"); d = 0; end
    wait (cnt == 32'd4); $display("waited %0d", cnt);
    @(posedge clk); acc = cnt + q[31:0]; $display("acc %b", acc);
    q[3:0] = 4'bz1x0; q[63:60] <= 4'hf; #1; $display("q %b", q);
    wide[99:90] = 10'h3ff; wide = wide + 100'd1; $display("wide %h", wide);
    for (i = 0; i < 8; i = i + 1) mem[i] = i * 32'd3;
    mem[3] = 32'hx; mem[i - 7 + 2] = d;
    $display("mem %h %h %h", mem[2], mem[3], mem[4]);
    acc = mem[3] + mem[2]; $display("m %b", acc);
    $display("idx %b", mem[d[2:0]]);
    #50 $display("cnt %0d hits %0d", cnt, hits);
    $finish;
  end
endmodule
