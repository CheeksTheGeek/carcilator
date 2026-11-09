`define CHK(id, c) if (c) $display("PASS %s", id); else $display("FAIL %s", id);
module t;
  integer fd, rc; byte bb[4];
  initial begin
    fd = $fopen("lrm_f3.bin", "wb"); $fwrite(fd, "%c%c%c%c", 8'h01, 8'h02, 8'h03, 8'h04); $fclose(fd);
    fd = $fopen("lrm_f3.bin", "rb"); rc = $fread(bb, fd); $fclose(fd);
    `CHK("21.3.fread-array", rc == 4 && bb[0] == 1 && bb[3] == 4)
    $finish;
  end
endmodule
