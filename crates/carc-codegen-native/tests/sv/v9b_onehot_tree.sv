// v9-bench trick 1 reducer: OpenTitan `prim_onehot_check` shape (the generate-loop `or_tree/and_tree/err_tree` of per-bit continuous assigns that
// read other bits of the same packed vector). At the LRM default the build log of OpenTitan has ~30 000 `unit ... cannot leave its fast body:
// may read `...or_tree (read of bits N+N)` before it stores it` messages and 383 forced-dynamic units; the two-state build has 4.
// Check: CARC_NATIVE_LOG=1 carcilator --binary ... | grep -c "cannot leave its fast body"; `schedule dynamic by first reason`.
module onehot_check #(parameter int AddrWidth = 5, parameter int OneHotWidth = 2**AddrWidth) (
  input logic [OneHotWidth-1:0] oh_i, input logic [AddrWidth-1:0] addr_i, input logic en_i, output logic err_o);
  localparam int NumLevels = AddrWidth;
  logic [2**(NumLevels+1)-2:0] or_tree, and_tree, err_tree;
  for (genvar level = 0; level < NumLevels+1; level++) begin : gen_tree
    localparam int Base0 = (2**level)-1;
    localparam int Base1 = (2**(level+1))-1;
    for (genvar offset = 0; offset < 2**level; offset++) begin : gen_level
      localparam int Pa = Base0 + offset;
      localparam int C0 = Base1 + 2*offset;
      localparam int C1 = Base1 + 2*offset + 1;
      if (level == NumLevels) begin : gen_leafs
        assign or_tree[Pa]  = oh_i[offset];
        assign and_tree[Pa] = oh_i[offset];
        assign err_tree[Pa] = 1'b0;
      end else begin : gen_nodes
        assign or_tree[Pa]  = or_tree[C0] || or_tree[C1];
        assign and_tree[Pa] = (!addr_i[AddrWidth-1-level] && and_tree[C0]) || (addr_i[AddrWidth-1-level] && and_tree[C1]);
        assign err_tree[Pa] = (or_tree[C0] && or_tree[C1]) || err_tree[C0] || err_tree[C1];
      end
    end
  end
  assign err_o = err_tree[0] || (or_tree[0] ^ en_i) || (or_tree[0] ^ and_tree[0]);
endmodule
module tb;
  reg clk = 0;
  always #1 clk = ~clk;
  reg [31:0] cnt = 0;
  reg [7:0] u;                        // never written: keeps the design four-state
  reg ux = 0;
  always @(posedge clk) begin cnt <= cnt + 32'd1; ux <= u[0] & cnt[0]; end
  wire [63:0] errs;
  generate for (genvar i = 0; i < 64; i++) begin : g
    wire [31:0] oh = 32'd1 << ((cnt + i) % 32);
    onehot_check c (.oh_i(oh), .addr_i(5'((cnt + i) % 32)), .en_i(1'b1), .err_o(errs[i]));
  end endgenerate
  initial begin
    #200000;
    $display("done %0d %0h", cnt, errs);
    $finish;
  end
endmodule
