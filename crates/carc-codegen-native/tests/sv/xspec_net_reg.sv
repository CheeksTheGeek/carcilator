// A net connected to an `output reg` that an `initial` block and a clocked `always` both write (the `axi_slv` of
// VeeR-EL2's testbench: `arready`, `rvalid`, ...) has one driver, the variable behind the port: the net is a
// two-plane field and its static readers stay static. `dat` is never initialised and stays X (X + 1).
module slv(input clk, input go, output reg rdy, output reg [3:0] dat, output reg vld);
  initial begin
    rdy = 1'b1;
    vld = 1'b0;
  end
  always @(posedge clk) begin
    if (go) begin
      rdy <= 1'b0;
      vld <= 1'b1;
      dat <= dat + 4'd1;
    end else begin
      rdy <= 1'b1;
      vld <= 1'b0;
    end
  end
endmodule
module tb;
  reg clk = 0;
  reg go = 0;
  reg [2:0] n = 0;
  wire rdy, vld;
  wire [3:0] dat;
  slv s(.clk(clk), .go(go), .rdy(rdy), .dat(dat), .vld(vld));
  wire fire = rdy & go;
  wire [3:0] shown = vld ? dat : 4'b0;
  reg [3:0] r1;
  reg r2;
  always #5 clk = ~clk;
  always @(posedge clk) begin
    n <= n + 3'd1;
    go <= n[1];
    r1 <= shown;
    r2 <= fire;
  end
  initial begin
    repeat (14) begin
      #10 $display("t=%0t go=%b rdy=%b vld=%b dat=%b fire=%b shown=%b r1=%b r2=%b", $time, go, rdy, vld, dat, fire, shown, r1, r2);
    end
    $finish;
  end
endmodule
