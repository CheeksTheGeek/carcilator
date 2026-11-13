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
    // an @address outside the array is an error that ends the load; earlier words stay loaded
    fd = $fopen("lrm_c.mem", "w"); $fwrite(fd, "@2 1\n@9 5\n@1 7\n"); $fclose(fd);
    for (a = 0; a < 4; a++) arr[a] = 16'hFFFF;
    $readmemh("lrm_c.mem", arr);
    `CHK("21.4.readmem-addr-outside-ends-load", arr[2] === 16'h0001 && arr[1] === 16'hFFFF && arr[0] === 16'hFFFF)
    // descending range: 3 down to 1, the fourth word is beyond the range and dropped
    fd = $fopen("lrm_d.mem", "w"); $fwrite(fd, "a\nb\nc\nd\n"); $fclose(fd);
    for (a = 0; a < 4; a++) arr[a] = 16'hFFFF;
    $readmemh("lrm_d.mem", arr, 3, 1);
    `CHK("21.4.readmem-descending-range", arr[3] === 16'h000A && arr[2] === 16'h000B && arr[1] === 16'h000C && arr[0] === 16'hFFFF)
    // an @address in the file outside the start..finish range given to the task: error, load ends
    fd = $fopen("lrm_e.mem", "w"); $fwrite(fd, "@3 1\n@0 2\n"); $fclose(fd);
    for (a = 0; a < 4; a++) arr[a] = 16'hFFFF;
    $readmemh("lrm_e.mem", arr, 2, 3);
    `CHK("21.4.readmem-addr-outside-start-finish", arr[3] === 16'h0001 && arr[0] === 16'hFFFF)
    $finish;
  end
endmodule
