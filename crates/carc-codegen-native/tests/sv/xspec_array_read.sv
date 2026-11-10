// Units that only read a small four-state array (constant indexes, struct elements) take the fast body
// while every element is known and the four-state body while one is X (LRM 6.8: an unwritten memory
// element is X). The array has elements written by continuous assignments (like VeeR's `pmp_chan_type`)
// and by the clock; reads with an index that may lie outside the array (LRM 7.4.6: X) keep the
// four-state body.
typedef struct packed { logic r, w, x; logic [1:0] mode; } cfg_t;
module tb;
  reg clk = 0;
  reg [3:0] sel = 0;
  reg [2:0] cnt = 0;
  cfg_t cfg [0:3];
  logic [1:0] chan [0:2];
  logic [3:0] mem [0:7];
  wire [3:0] ok;
  wire [1:0] c1;
  wire [3:0] m3;
  wire [3:0] md;
  wire [3:0] mo;
  assign chan[0] = 2'd1;
  assign chan[1] = cnt[0] ? 2'd2 : 2'd3;
  // chan[2] is never written: X
  genvar r;
  generate
    for (r = 0; r < 4; r = r + 1) begin : g
      assign ok[r] = (chan[0] == 2'd1 & cfg[r].r) | (chan[1] == 2'd2 & cfg[r].w);
    end
  endgenerate
  assign c1 = chan[1] ^ {1'b0, chan[0][0]};
  assign m3 = mem[3] + mem[5];
  assign md = mem[sel[2:0]];
  assign mo = mem[sel];
  reg [3:0] r1, r2, r3, r4;
  reg [1:0] r5;
  always #5 clk = ~clk;
  always @(posedge clk) begin
    cnt <= cnt + 3'd1;
    sel <= sel + 4'd1;
    r1 <= ok;
    r2 <= m3;
    r3 <= md;
    r4 <= mo;
    r5 <= c1;
    if (cnt == 3'd1) begin
      cfg[0] <= 5'b10110;
      cfg[1] <= 5'b01001;
      cfg[2] <= 5'b11111;
      cfg[3] <= 5'b00100;
    end
    if (cnt == 3'd3) begin
      mem[3] <= 4'd5;
      mem[5] <= 4'd9;
    end
    if (cnt == 3'd5) begin
      mem[0] <= 4'd1; mem[1] <= 4'd2; mem[2] <= 4'd3; mem[4] <= 4'd4; mem[6] <= 4'd6; mem[7] <= 4'd7;
    end
  end
  initial begin
    repeat (20) begin
      #10 $display("t=%0t ok=%b m3=%b md=%b mo=%b c1=%b r1=%b r2=%b r3=%b r4=%b r5=%b", $time, ok, m3, md, mo, c1, r1, r2, r3, r4, r5);
    end
    $finish;
  end
endmodule
