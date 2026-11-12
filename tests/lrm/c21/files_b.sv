`define CHK(id, c) if (c) $display("PASS %s", id); else $display("FAIL %s", id);
module t;
  integer fd, rc, c, a, b, pos; string s; reg [7:0] r8; reg [8*8-1:0] str8; real fr; byte bb[4];
  initial begin
    fd = $fopen("lrm_g1.txt", "w");
    $fdisplay(fd, "line1 %0d", 10);
    $fwrite(fd, "line2 ");
    $fwrite(fd, "%h\n", 8'hab);
    $fclose(fd);
    fd = $fopen("lrm_g1.txt", "r");
    rc = $fgets(s, fd);
    `CHK("21.3.fgets-line", s == "line1 10\n" && rc == 9)
    rc = $fscanf(fd, "line2 %h", a);
    `CHK("21.3.fscanf-h", rc == 1 && a == 8'hab)
    $fclose(fd);
    // sscanf
    rc = $sscanf("12 ab 3.5", "%d %h %f", a, b, fr);
    `CHK("21.3.sscanf-multi", rc == 3 && a == 12 && b == 8'hab && fr == 3.5)
    rc = $sscanf("hello world", "%s", str8);
    `CHK("21.3.sscanf-s", rc == 1 && str8 == "hello")
    rc = $sscanf("abc", "%d", a);
    `CHK("21.3.sscanf-nomatch", rc == 0)
    rc = $sscanf("0101", "%b", a);
    `CHK("21.3.sscanf-b", rc == 1 && a == 5)
    rc = $sscanf("777", "%o", a);
    `CHK("21.3.sscanf-o", rc == 1 && a == 511)
    rc = $sscanf("A", "%c", a);
    `CHK("21.3.sscanf-c", rc == 1 && a == 65)
    rc = $sscanf("5 6", "%d %*d", a);
    `CHK("21.3.sscanf-skip", rc == 1 && a == 5)
    rc = $sscanf("1x", "%d", a);
    `CHK("21.3.sscanf-partial", rc == 1 && a == 1)
    rc = $sscanf("", "%d", a);
    `CHK("21.3.sscanf-empty-eof", rc == -1 || rc == 0)
    rc = $sscanf("7", "%2d", a);
    `CHK("21.3.sscanf-width", rc == 1 && a == 7)
    rc = $sscanf("12345", "%2d", a);
    `CHK("21.3.sscanf-width-limit", a == 12)
    // fread
    fd = $fopen("lrm_f3.bin", "wb"); $fwrite(fd, "%c%c%c%c", 8'h01, 8'h02, 8'h03, 8'h04); $fclose(fd);
    fd = $fopen("lrm_f3.bin", "rb"); rc = $fread(r8, fd); $fclose(fd);
    `CHK("21.3.fread-reg", rc == 1 && r8 == 8'h01)
    fd = $fopen("lrm_f3.bin", "rb"); rc = $fread(a, fd); $fclose(fd);
    `CHK("21.3.fread-bigendian", a == 32'h01020304)
    fd = $fopen("lrm_g1.txt", "r"); rc = $ferror(fd, s);
    `CHK("21.3.7.ferror-none-zero", rc == 0)
    `CHK("21.3.7.ferror-none-str-cleared", s == "")
    $fclose(fd);
    $finish;
  end
endmodule
