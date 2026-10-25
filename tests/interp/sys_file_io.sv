// $fopen/$fwrite/$fclose/$fflush, $fgets/$fscanf/$sscanf, $readmemh ranges, $value$plusargs.
module sys_file_io;
  integer fd, n, a, b;
  string line;
  string greeting = "dflt";
  logic [15:0] mem [0:7];
  logic [7:0] bm [0:3];
  int unsigned cnt = 7;
  longint unsigned big = 5;
  initial begin
    fd = $fopen("sys_file_io.tmp", "w");
    $fwrite(fd, "10 20\n");
    $fdisplay(fd, "abc %0d", 42);
    $fflush(fd);
    $fclose(fd);
    fd = $fopen("sys_file_io.tmp", "r");
    n = $fscanf(fd, "%d %d", a, b);
    $display("scanf n=%0d a=%0d b=%0d", n, a, b);
    n = $fgets(line, fd);
    $display("fgets n=%0d [%s]", n, line);
    n = $fgets(line, fd);
    $display("fgets n=%0d [%s]", n, line);
    n = $fgets(line, fd);
    $display("fgets n=%0d", n);
    $fclose(fd);
    n = $sscanf("7 x", "%d", a);
    $display("sscanf n=%0d a=%0d", n, a);

    fd = $fopen("sys_file_io.hex", "w");
    for (int i = 0; i < 8; i++) $fwrite(fd, "%04x\n", i * 17 + 1);
    $fclose(fd);
    foreach (mem[i]) mem[i] = 16'hdead;
    $readmemh("sys_file_io.hex", mem);
    $display("%h %h %h", mem[0], mem[3], mem[7]);
    fd = $fopen("sys_file_io.hex6", "w");
    for (int i = 0; i < 6; i++) $fwrite(fd, "%04x\n", i * 3 + 9);
    $fclose(fd);
    foreach (mem[i]) mem[i] = 16'hdead;
    $readmemh("sys_file_io.hex6", mem, 2);
    $display("%h %h %h", mem[0], mem[2], mem[7]);
    foreach (mem[i]) mem[i] = 16'hdead;
    fd = $fopen("sys_file_io.hex3", "w");
    for (int i = 0; i < 3; i++) $fwrite(fd, "%04x\n", i * 5 + 2);
    $fclose(fd);
    $readmemh("sys_file_io.hex3", mem, 1, 3);
    $display("%h %h %h %h %h", mem[0], mem[1], mem[3], mem[4], mem[7]);
    fd = $fopen("sys_file_io.bin", "w");
    $fwrite(fd, "1010_0101 0000_1111\n11110000\n");
    $fclose(fd);
    $readmemb("sys_file_io.bin", bm);
    $display("%b %b %b", bm[0], bm[1], bm[2]);

    if ($value$plusargs("greeting=%s", greeting)) $display("plusarg found");
    else $display("plusarg absent [%s]", greeting);
    if ($value$plusargs("cnt=%d", cnt)) $display("cnt found");
    else $display("cnt absent %0d", cnt);
    if ($value$plusargs("big=%d", big)) $display("big found");
    else $display("big absent %0d", big);
    $display("test$plusargs %0d", $test$plusargs("nothere"));
    $finish;
  end
endmodule
