// One combinational cluster of conditionally stored outputs (two per unit), each read by a clocked process with its own trigger set
// (`posedge clk or posedge r1`, `posedge clk or negedge r2`): 160 reader groups. The guarded slow sequence of the cluster hands one changed flag per group back;
// the old return type of the out-of-line sequence, u32, could not hold more than 32 (`fx >> 36` overflowed in the generated crate,
// found on VeeR-EL2). `d` and `en` hold X at times, so the slow sequence runs.
module tb;
  localparam int N = 80;
  bit clk = 0;
  always #5 clk = ~clk;
  reg [N-1:0] rsv = '0;
  reg [N-1:0] d;
  reg [N-1:0] en;
  reg [N-1:0] q, q2;
  integer cyc = 0;
  genvar g;
  for (g = 0; g < N; g++) begin : cl
    logic o, p, r1, r2;
    always @(posedge clk) begin r1 <= rsv[g]; r2 <= rsv[(g + 5) % N]; end
    always @* if (en[g]) begin o = d[g] ^ d[(g + 1) % N]; p = d[g] & en[(g + 3) % N]; end
    always @(posedge clk or posedge r1) if (r1) q[g] <= 1'b0; else q[g] <= o;
    always @(posedge clk or negedge r2) if (!r2) q2[g] <= 1'b1; else q2[g] <= p;
  end
  always @(posedge clk) begin
    cyc <= cyc + 1;
    d <= (cyc == 3) ? 'x : (cyc == 6) ? {N / 4{4'h5}} : d + {N{1'b1}} / 7;
    en <= (cyc == 2) ? '1 : (cyc == 5) ? {N / 8{8'h0f}} : (cyc == 9) ? 'x : en ^ N'(16'h1234);
    rsv <= (cyc < 2 || cyc > 30) ? '0 : (N'(1) << (cyc % N)) | rsv;
    if (cyc < 60) $display("%0d d=%h en=%h q=%h q2=%h", cyc, d, en, q, q2);
    if (cyc == 60) $finish;
  end
endmodule
