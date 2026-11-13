`define CHK(id, c) if (c) $display("PASS %s", id); else $display("FAIL %s", id);
module t;
  integer fd, rc; logic [35:0] a; logic [7:0] c; logic [11:0] xr; logic [31:0] d; integer k; logic [7:0] zb [0:7]; logic [7:0] ub [0:3]; logic [11:0] rt; logic [11:0] xv = 12'b10x1_z010_0011;
  logic [35:0] v = 36'h1_2345_6789; logic [7:0] w = 8'hAB;
  initial begin
    // 21.3.4.3: %u reads unformatted two-valued data: each 32-bit word of the destination is 4 bytes
    fd = $fopen("lrm_scanbin.bin", "wb");
    $fwrite(fd, "%u%u", v, w);
    // a hand-written %z item: 12 bits = 'a' word 0xB23 and 'b' word 0x280 (bits 9 and 7 unknown)
    $fwrite(fd, "%c%c%c%c%c%c%c%c", 8'h23, 8'h0B, 8'h00, 8'h00, 8'h80, 8'h02, 8'h00, 8'h00);
    $fclose(fd);
    fd = $fopen("lrm_scanbin.bin", "rb");
    rc = $fscanf(fd, "%u%u", a, c);
    `CHK("21.3.4.fscanf-u-two-items", rc == 2 && a == 36'h1_2345_6789 && c == 8'hAB)
    rc = $fscanf(fd, "%z", xr);
    `CHK("21.3.4.fscanf-z-a-and-b-planes", rc == 1 && xr === 12'b10x1_z010_0011)
    rc = $fscanf(fd, "%u", d);
    `CHK("21.3.4.fscanf-u-at-eof-returns-eof", rc == -1 || rc == 0)
    $fclose(fd);
    // 21.2.1.7 writer: %z writes the a and b planes (x: a=1,b=1; z: a=0,b=1), %u a two-state value (x, z are 0)
    fd = $fopen("lrm_scanbin2.bin", "wb");
    $fwrite(fd, "%z%u", xv, xv);
    $fclose(fd);
    fd = $fopen("lrm_scanbin2.bin", "rb");
    for (k = 0; k < 8; k = k + 1) zb[k] = $fgetc(fd);
    for (k = 0; k < 4; k = k + 1) ub[k] = $fgetc(fd);
    `CHK("21.2.1.7.fwrite-z-writes-a-and-b-planes",
         zb[0] == 8'h23 && zb[1] == 8'h0B && zb[2] == 0 && zb[3] == 0 && zb[4] == 8'h80 && zb[5] == 8'h02 && zb[6] == 0 && zb[7] == 0)
    `CHK("21.2.1.7.fwrite-u-x-and-z-write-as-0", ub[0] == 8'h23 && ub[1] == 8'h09 && ub[2] == 0 && ub[3] == 0)
    $fclose(fd);
    fd = $fopen("lrm_scanbin2.bin", "rb");
    rc = $fscanf(fd, "%z", rt);
    `CHK("21.2.1.7.z-round-trip-keeps-x-and-z", rc == 1 && rt === xv)
    $fclose(fd);
    $finish;
  end
endmodule
