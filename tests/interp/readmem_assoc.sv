// $readmem/$writemem on associative arrays (VL_READMEM_N / VL_WRITEMEM_N for VlAssocArray).
module readmem_assoc;
  reg [7:0] a [int];
  reg [7:0] line_b;
  integer fd, c;
  string s;
  initial begin
    fd = $fopen("ra_in.mem", "w");
    $fwrite(fd, "0a\n0b\n@10\n20\n21\n@100\n77\n");
    $fclose(fd);
    a[300] = 8'h99;
    $readmemh("ra_in.mem", a);
    $display("size=%0d a[0]=%h a[1]=%h a[16]=%h a[17]=%h a[256]=%h a[300]=%h", a.size(), a[0], a[1], a[16], a[17], a[256], a[300]);
    $writememh("ra_out.mem", a);
    fd = $fopen("ra_out.mem", "r");
    while (!$feof(fd)) begin
      c = $fgets(s, fd);
      if (c != 0) $write("out: %s", s);
    end
    $fclose(fd);
    $finish;
  end
endmodule
