// Parameter arrays of four-state elements (OpenTitan kmac AppCfg, spi_tpm TpmReturnByHwAddr; lane v9-xarrf): a table of
// packed structs of 100 bits (limbs) and a table of bytes with X and Z bits, read by a constant and a dynamic index,
// an index outside the table (LRM 7.4.6: X), and one part select of an element.
typedef struct packed { logic [79:0] prefix; logic [15:0] len; logic en; logic [2:0] mode; } cfg_t;
module tb;
  localparam cfg_t APP [3] = '{ '{prefix: 80'hdead_beef_0123_4567_89ab, len: 16'd7, en: 1'b1, mode: 3'd2},
                                '{prefix: 80'h1, len: 16'd9, en: 1'b0, mode: 3'd5},
                                '{prefix: 80'hffff_0000_ffff_0000_ffff, len: 16'd1, en: 1'b1, mode: 3'd7} };
  localparam logic [7:0] TBL [4] = '{8'h11, 8'hx2, 8'h3z, 8'h44};
  reg clk = 0;
  always #5 clk = ~clk;
  reg [7:0] cnt = 8'h01;
  wire [15:0] l1 = APP[cnt[1:0]].len;
  wire [79:0] p1 = APP[1].prefix ^ {10{cnt}};
  wire [7:0] t1 = TBL[cnt[2:0]] ^ 8'h0f;
  wire t2 = APP[cnt[1:0]].en & cnt[0];
  wire [3:0] t3 = TBL[2][3:0] | cnt[3:0];
  reg [15:0] r1;
  reg [79:0] r2;
  reg [7:0] r3;
  reg r4;
  reg [3:0] r5;
  always @(posedge clk) begin
    cnt <= cnt + 8'd1;
    r1 <= l1; r2 <= p1; r3 <= t1; r4 <= t2; r5 <= t3;
  end
  initial begin
    repeat (9) begin
      #10 $display("t=%0t %0d %h %b %b %b", $time, r1, r2, r3, r4, r5);
    end
    $finish;
  end
endmodule
