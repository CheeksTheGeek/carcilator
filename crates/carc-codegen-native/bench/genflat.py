import sys
n = int(sys.argv[1])
cycles = int(sys.argv[2]) if len(sys.argv) > 2 else 1000000
o = ["module top;\n  logic clk = 0;\n  logic [31:0] acc = 0;\n"]
for k in range(n):
    o.append(f"  logic [31:0] r{k}, s{k};\n")
o.append("  always_ff @(posedge clk) begin\n")
for k in range(n):
    o.append(f"    r{k} <= r{k} * 32'd{2*k+3} + acc + 32'd{k};\n")
    o.append(f"    s{k} <= (r{k} ^ (s{k} << {k%7+1})) + (acc >> {k%5+1});\n")
o.append("  end\n  logic [31:0] x;\n  always_comb x = " + " ^ ".join(f"r{k} ^ s{k}" for k in range(n)) + ";\n")
o.append(f"  integer c;\n  always #1 clk = ~clk;\n  initial begin\n    for (c=0;c<{cycles};c++) begin\n      @(posedge clk);\n      acc = acc + 1;\n    end\n")
o.append("    $display(\"%h\", x);\n    $finish;\n  end\nendmodule\n")
print("".join(o))
