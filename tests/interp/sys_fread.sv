// $fread into a scalar and into unpacked arrays (VL_FREAD_I): big-endian bytes, partial elements.
module sys_fread;
  integer fd, code, i;
  int unsigned addr;
  reg [13:0] up [5:3];
  reg [15:0] dn [3:5];
  reg [23:0] odd;
  initial begin
    fd = $fopen("fr.bin", "wb");
    for (i = 0; i < 24; i++) $fwrite(fd, "%c", 8'(i * 11 + 200));
    $fclose(fd);
    fd = $fopen("fr.bin", "rb");
    code = $fread(addr, fd);
    $display("code=%0d addr=%h", code, addr);
    foreach (up[k]) up[k] = '1;
    code = $fread(up, fd);
    $display("code=%0d up=%h %h %h", code, up[5], up[4], up[3]);
    foreach (dn[k]) dn[k] = '1;
    code = $fread(dn, fd, 4, 1);
    $display("code=%0d dn=%h %h %h", code, dn[3], dn[4], dn[5]);
    odd = '1;
    code = $fread(odd, fd);
    $display("code=%0d odd=%h", code, odd);
    code = $fread(addr, fd);
    $display("code=%0d addr=%h eof=%0d", code, addr, $feof(fd));
    $fclose(fd);
    $finish;
  end
endmodule
