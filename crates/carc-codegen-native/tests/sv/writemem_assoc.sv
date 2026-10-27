// $writemem of an associative array and of unpacked arrays; @OUT@ is the output directory.
module t;
  reg [5:0] assoc_c[int];
  reg [95:0] assoc_w[int];
  reg [6:0] assoc_empty[int];
  reg [7:0] mem[2:5];
  reg [3:0] down[3:0];
  initial begin
    assoc_c[3] = 6'h0a;
    assoc_c[4] = 6'h1b;
    assoc_c[300] = 6'h2c;
    assoc_w[1] = 96'h1_00000002_00000003;
    mem[2] = 8'h12;
    mem[3] = 8'hx4;
    mem[4] = 8'h56;
    mem[5] = 8'hzz;
    down[3] = 4'h1; down[2] = 4'h2; down[1] = 4'h3; down[0] = 4'h4;
    $writememh("@OUT@/c_h.mem", assoc_c);
    $writememb("@OUT@/c_b.mem", assoc_c);
    $writememh("@OUT@/w_h.mem", assoc_w);
    $writememb("@OUT@/empty.mem", assoc_empty);
    $writememh("@OUT@/mem_h.mem", mem);
    $writememb("@OUT@/mem_b_part.mem", mem, 3, 4);
    $writememh("@OUT@/mem_rev.mem", mem, 5, 3);
    $writememh("@OUT@/down.mem", down);
    $finish;
  end
endmodule
