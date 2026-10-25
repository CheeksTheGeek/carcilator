// $readmem file syntax: // and /* */ comments, # comments, @ addresses, underscores, start/finish.
module readmem_syntax;
  reg [7:0] m [2:9];
  reg [7:0] d [9:2];
  integer i, fd;
  initial begin
    fd = $fopen("rs.mem", "w");
    $fwrite(fd, "# hash comment 99\n// line comment 77\n/* block\n   comment 55 */ 0a 0b_c /*mid*/ 0d\n@6 11 22\n@4 33 // tail\n");
    $fclose(fd);
    for (i = 2; i < 10; i++) begin m[i] = 8'hee; d[i] = 8'hee; end
    $readmemh("rs.mem", m);
    for (i = 2; i < 10; i++) $write("%h ", m[i]);
    $write("\n");
    for (i = 2; i < 10; i++) m[i] = 8'hee;
    $readmemh("rs.mem", m, 4);
    for (i = 2; i < 10; i++) $write("%h ", m[i]);
    $write("\n");
    $readmemh("rs.mem", d);
    for (i = 2; i < 10; i++) $write("%h ", d[i]);
    $write("\n");
    $readmemh("nonexistent.mem", m);
    $finish;
  end
endmodule
