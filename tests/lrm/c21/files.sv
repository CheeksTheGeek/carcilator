`define CHK(id, c) if (c) $display("PASS %s", id); else $display("FAIL %s", id);
module t;
  integer fd, fd2, rc, c, a, b, pos; string s; reg [31:0] mcd; reg [15:0] arr[0:3];
  function automatic string rdline(integer f); string r = ""; integer ch; begin ch = $fgetc(f); while (ch != -1) begin r = {r, string'(byte'(ch))}; if (ch == 10) break; ch = $fgetc(f); end return r; end endfunction
  initial begin
    fd = $fopen("lrm_f1.txt", "w");
    `CHK("21.3.fopen-w", fd != 0)
    `CHK("21.3.1.fd-msb-set", fd[31] == 1'b1)
    $fdisplay(fd, "line1 %0d", 10);
    $fwrite(fd, "line2 ");
    $fwrite(fd, "%h\n", 8'hab);
    $fdisplayb(fd, 4'd5);
    $fclose(fd);
    fd = $fopen("lrm_f1.txt", "r");
    `CHK("21.3.fopen-r", fd != 0)
    s = rdline(fd);
    `CHK("21.3.fgetc-newline", s == "line1 10\n")
    s = rdline(fd);
    c = $fgetc(fd);
    `CHK("21.3.fgetc-char", c == "0")
    rc = $ungetc(c, fd);
    c = $fgetc(fd);
    `CHK("21.3.ungetc", c == "0")
    pos = $ftell(fd);
    `CHK("21.3.ftell", pos == 19)
    rc = $fseek(fd, 0, 0);
    `CHK("21.3.fseek-set", rc == 0 && $ftell(fd) == 0)
    rc = $fseek(fd, 2, 0);
    c = $fgetc(fd);
    `CHK("21.3.fseek-read", c == "n")
    rewind_chk: begin
      rc = $rewind(fd);
      `CHK("21.3.rewind", $ftell(fd) == 0)
    end
    rc = $fseek(fd, 0, 2);
    `CHK("21.3.fseek-end", $ftell(fd) == 23)
    c = $fgetc(fd);
    `CHK("21.3.fgetc-eof", c == -1)
    `CHK("21.3.feof", $feof(fd) != 0)
    $fclose(fd);
    fd = $fopen("lrm_nonexistent_dir/x.txt", "r");
    `CHK("21.3.fopen-fail-0", fd == 0)
    fd = $fopen("lrm_f2.txt", "a");
    $fwrite(fd, "A");
    $fclose(fd);
    fd = $fopen("lrm_f2.txt", "a"); $fwrite(fd, "B"); $fclose(fd);
    fd = $fopen("lrm_f2.txt", "r"); s = rdline(fd); $fclose(fd);
    `CHK("21.3.fopen-append", s == "AB")
    // fflush + file sync
    fd = $fopen("lrm_f4.txt", "w"); $fwrite(fd, "z"); $fflush(fd);
    fd2 = $fopen("lrm_f4.txt", "r"); c = $fgetc(fd2);
    `CHK("21.3.fflush", c == "z")
    $fclose(fd2); $fclose(fd);
    // MCD
    mcd = $fopen("lrm_m1.txt");
    `CHK("21.3.1.mcd-single-bit-not-stdout", $onehot(mcd) && mcd[0] == 0 && mcd[31] == 0)
    $fdisplay(mcd, "to mcd");
    $fdisplay(mcd | 1, "both");
    $fclose(mcd);
    fd = $fopen("lrm_m1.txt", "r"); s = rdline(fd); s = rdline(fd); $fclose(fd);
    `CHK("21.3.mcd-stdout-bit0", s == "both\n")
    // stdin/stdout/stderr descriptors
    $fdisplay(32'h8000_0001, "to stdout fd");
    $fdisplay(32'h8000_0002, "to stderr fd");
    $fdisplay(1, "to stdout mcd1");
    // fstrobe / fmonitor
    fd = $fopen("lrm_f5.txt", "w"); a = 1;
    $fstrobe(fd, "S%0d", a); a = 2;
    #1 $fclose(fd);
    fd = $fopen("lrm_f5.txt", "r"); s = rdline(fd); $fclose(fd);
    `CHK("21.3.fstrobe-final", s == "S2\n")
    // readmem
    fd = $fopen("lrm_h.mem", "w");
    $fwrite(fd, "// comment\n@2 AB_C /* block */ 0x1\n 1234\n");
    $fclose(fd);
    for (a = 0; a < 4; a++) arr[a] = 16'hFFFF;
    $readmemh("lrm_h.mem", arr);
    `CHK("21.4.readmemh-untouched-below-@2", arr[0] === 16'hFFFF && arr[1] === 16'hFFFF)
    `CHK("21.4.readmemh-addr-underscore", arr[2] === 16'h0ABC)
    `CHK("21.4.readmemh-x-digit", arr[3] === 16'h00x1)
    fd = $fopen("lrm_b.mem", "w"); $fwrite(fd, "1010\n0x1z\n"); $fclose(fd);
    $readmemb("lrm_b.mem", arr);
    `CHK("21.4.readmemb", arr[0] === 16'h000A && arr[1] === 16'b000000000000_0x1z)
    $readmemb("lrm_b.mem", arr, 2);
    `CHK("21.4.readmemb-start", arr[2] === 16'h000A)
    $readmemb("lrm_b.mem", arr, 3, 3);
    `CHK("21.4.readmemb-start-finish", arr[3] === 16'h000A)
    arr[0] = 0; arr[1] = 0; arr[2] = 0; arr[3] = 0;
    $writememh("lrm_w.mem", arr);
    fd = $fopen("lrm_w.mem", "r"); s = rdline(fd); $fclose(fd);
    `CHK("21.5.writememh", s == "0000\n")
    arr[0] = 16'hBEEF; arr[1] = 16'hxxxx;
    $writememb("lrm_wb.mem", arr, 0, 1);
    fd = $fopen("lrm_wb.mem", "r"); s = rdline(fd); $fclose(fd);
    `CHK("21.5.writememb", s == "1011111011101111\n")
    $finish;
  end
endmodule
