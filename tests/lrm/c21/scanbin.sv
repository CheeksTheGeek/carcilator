`define CHK(id, c) if (c) $display("PASS %s", id); else $display("FAIL %s", id);
module t;
  integer fd, rc; logic [35:0] a; logic [7:0] c; logic [11:0] xr; logic [31:0] d;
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
    $finish;
  end
endmodule
