// `?:` arms that are plain reads of four-state variables (lane v9-xcen): the unit takes its fast body when the selected arm is known,
// whatever the other arm holds (never written, X for some cycles, or X in bits the select does not pick); an unknown select and an
// unknown selected arm still give X (LRM 11.4.11: an unknown condition merges the arms bit by bit).
module tb;
  reg clk = 0;
  reg [7:0] cnt = 8'h01;
  reg sel = 0;
  reg selx;                 // X until cycle 3
  reg [15:0] nev;           // never written
  reg [15:0] k16 = 16'h1234;
  reg [15:0] t16;           // X on odd counts
  reg [199:0] nw;           // never written, wide
  reg [199:0] kw = 200'h123456789abcdef;
  reg [199:0] pw;           // X in its upper limb only
  wire [15:0] o0 = sel ? k16 : nev;
  wire [15:0] o1 = sel ? nev : k16;
  wire [15:0] o2 = selx ? k16 : k16;
  wire [15:0] o3 = selx ? k16 : t16;
  wire [199:0] o4 = sel ? kw : nw;
  wire [7:0] o5 = sel ? kw[7:0] : pw[199:192];
  wire [7:0] o6 = sel ? pw[199:192] : kw[7:0];
  wire [15:0] o7 = (cnt[1] ? k16 : t16) + (cnt[0] ? t16 : k16);
  reg [15:0] q0, q1, q2, q3, q7;
  reg [199:0] q4;
  reg [7:0] q5, q6;
  always #5 clk = ~clk;
  always @(posedge clk) begin
    cnt <= cnt + 8'd1;
    if (cnt == 8'hfe) begin nev <= 16'h5; nw <= {200{1'b1}}; end
    sel <= cnt[2];
    if (cnt > 3) selx <= cnt[1];
    t16 <= cnt[0] ? 16'hxxxx : {8'h0, cnt};
    pw <= {{8{cnt[0]}}, 8'hxx} | {cnt, 8'h0} ;
    q0 <= o0; q1 <= o1; q2 <= o2; q3 <= o3; q4 <= o4; q5 <= o5; q6 <= o6; q7 <= o7;
  end
  initial begin
    repeat (24) begin
      #10 $display("t=%0t sel=%b selx=%b %h %h %h %h %h %h %h %h", $time, sel, selx, q0, q1, q2, q3, q4, q5, q6, q7);
    end
    $finish;
  end
endmodule
