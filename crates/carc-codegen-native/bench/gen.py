import sys
n=int(sys.argv[1])
out=[]
for k in range(n):
    out.append(f"""module m{k}(input logic clk, input logic [31:0] i, output logic [31:0] o);
  logic [31:0] r, s;
  always_ff @(posedge clk) begin
    r <= r * 32'd{2*k+3} + i + 32'd{k};
    s <= (r ^ (s << {k%7+1})) + (i >> {k%5+1});
  end
  assign o = r ^ s;
endmodule
""")
out.append("module top;\n  logic clk = 0;\n  logic [31:0] acc = 0;\n")
for k in range(n):
    out.append(f"  logic [31:0] o{k};\n  m{k} u{k}(.clk(clk), .i(acc + 32'd{k}), .o(o{k}));\n")
out.append("  integer c;\n  always #1 clk = ~clk;\n  initial begin\n    for (c=0;c<200000;c++) begin\n      @(posedge clk);\n      acc = acc + 1;\n    end\n")
out.append("    $display(\"%h\", " + " ^ ".join(f"o{k}" for k in range(n)) + ");\n    $finish;\n  end\nendmodule\n")
print("".join(out))
