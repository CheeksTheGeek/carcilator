// Unpacked arrays of two-state vectors on the static path: constant and variable index
// writes in clocked and combinational units, out-of-range index, a read-modify memory.
module memsub (input logic clk, input logic we, input logic [2:0] wa, input logic [2:0] ra,
               input logic [15:0] wd, output logic [15:0] rd);
  logic [15:0] mem [0:5];
  always_ff @(posedge clk) if (we) mem[wa] <= wd;
  assign rd = mem[ra];
endmodule

module mem_static;
  logic clk = 0;
  logic we;
  logic [2:0] wa, ra;
  logic [15:0] wd, rd;
  bit [7:0] cnt [3:0];
  bit [7:0] sum;
  bit [4:0] big [1:4][0:1];
  bit [4:0] bsel;
  bit [11:0] desc [5:2];
  bit [11:0] dsel;
  bit [2:0] k;
  memsub u (.clk, .we, .wa, .ra, .wd, .rd);
  always_ff @(posedge clk) begin
    cnt[0] <= cnt[0] + 8'd1;
    cnt[3] <= cnt[3] + cnt[0];
    cnt[k[1:0]] <= cnt[k[1:0]] ^ 8'h5a;
    big[1 + k[1:0]][k[2]] <= wd[4:0];
    desc[wa] <= {wd[3:0], desc[ra][7:0]};
    desc[3][11:8] <= wd[7:4] + desc[2][3:0];
  end
  always_comb sum = cnt[0] + cnt[1] + cnt[2] + cnt[3];
  always_comb dsel = desc[ra] ^ desc[5];
  always_comb bsel = big[2][1] ^ big[4][0];
  always #5 clk = ~clk;
  initial begin
    we = 0; wa = 0; ra = 0; wd = 0; k = 0;
    for (int i = 0; i < 40; i++) begin
      @(negedge clk);
      we = (i % 3) != 2;
      wa = 3'(i * 5 + 1);
      ra = 3'(i * 3);
      wd = 16'(i * 4099 + 17);
      k = 3'(i);
      #2 $display("%0d rd=%h sum=%h bsel=%h dsel=%h cnt=%h %h %h %h", i, rd, sum, bsel, dsel, cnt[0], cnt[1], cnt[2], cnt[3]);
    end
    $finish;
  end
endmodule
