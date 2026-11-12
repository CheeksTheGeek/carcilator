`define CHK(id, c) if (c) $display("PASS %s", id); else $display("FAIL %s", id);
// 21.4: loading continues "until either the highest address in the memory is reached or the data file is
// completely read": data words beyond the array are not stored and are not an error.
module t;
  integer fd, a; reg [15:0] arr[0:3];
  initial begin
    fd = $fopen("lrm_oob.mem", "w");
    $fwrite(fd, "@2 AB_C 0x1 1234 5678\n");
    $fclose(fd);
    for (a = 0; a < 4; a++) arr[a] = 16'hFFFF;
    $readmemh("lrm_oob.mem", arr);
    `CHK("21.4.readmem-out-of-range-words-dropped", arr[2] === 16'h0ABC && arr[3] === 16'h00x1 && arr[0] === 16'hFFFF)
    // two words for the one-word range 3..3: a warning, the first word is loaded, loading ends there
    fd = $fopen("lrm_b.mem", "w"); $fwrite(fd, "1010\n0x1z\n"); $fclose(fd);
    for (a = 0; a < 4; a++) arr[a] = 16'hFFFF;
    $readmemb("lrm_b.mem", arr, 3, 3);
    `CHK("21.4.readmemb-start-finish", arr[3] === 16'h000A && arr[2] === 16'hFFFF)
    $finish;
  end
endmodule
