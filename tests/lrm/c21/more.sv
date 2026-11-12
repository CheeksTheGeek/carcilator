`define CHK(id, c) if (c) $display("PASS %s", id); else $display("FAIL %s", id);
module t;
  integer fd, rc, a = 1, b = 2; string s, l1, l2; reg [31:0] mcd1, mcd2; reg [7:0] byte8 = 8'd5; reg [2:0] r3 = 3'd2;
  logic [15:0] sw;
  function automatic string rdline(integer f); string r = ""; integer ch; begin ch = $fgetc(f); while (ch != -1) begin r = {r, string'(byte'(ch))}; if (ch == 10) break; ch = $fgetc(f); end return r; end endfunction
  sub u();
  initial begin
    // 21.2.1: arguments without a format are decimal for $display, binary for $displayb, hex for $displayh,
    // octal for $displayo (width as %d: the digits of the largest value of the type)
    $display("default:%s", $sformatf("%0s", ""));
    $display(byte8);
    $displayh(byte8, 8'hab);
    $displayb(r3);
    $displayo(r3);
    // 21.3.3 $swrite family: formatted write to a string/variable
    $swrite(s, "a=%0d b=%0d", a, b);
    `CHK("21.3.3.swrite", s == "a=1 b=2")
    $swriteh(s, 8'hab, 8'hcd);
    `CHK("21.3.3.swriteh-default-hex", s == "abcd")
    $swriteb(s, 3'b101);
    `CHK("21.3.3.swriteb-default-binary", s == "101")
    $swriteo(s, 6'o17);
    `CHK("21.3.3.swriteo-default-octal", s == "17")
    $swrite(sw, "%s", "ab");
    `CHK("21.3.3.swrite-to-vector", sw == 16'h6162)
    // 21.3.1 $fclose: the descriptor is released; closing releases the multichannel channel for reuse
    mcd1 = $fopen("lrm_m_a.txt"); mcd2 = $fopen("lrm_m_b.txt");
    `CHK("21.3.1.mcd-distinct-channels", mcd1 != mcd2 && $onehot(mcd1) && $onehot(mcd2))
    $fdisplay(mcd1 | mcd2, "both files");
    $fclose(mcd1); $fclose(mcd2);
    fd = $fopen("lrm_m_a.txt", "r"); l1 = rdline(fd); $fclose(fd);
    fd = $fopen("lrm_m_b.txt", "r"); l2 = rdline(fd); $fclose(fd);
    `CHK("21.3.1.mcd-or-writes-all-channels", l1 == "both files\n" && l2 == "both files\n")
    fd = $fopen("lrm_m_a.txt", "w");
    $fdisplay(fd, "first"); $fclose(fd); $fdisplay(fd, "after close");
    fd = $fopen("lrm_m_a.txt", "r"); l1 = rdline(fd); l2 = rdline(fd); $fclose(fd);
    `CHK("21.3.1.fclose-stops-writes", l1 == "first\n" && l2 == "")
    // 21.3.2 $fmonitor: writes to the file whenever an argument changes, at the end of the time step
    fd = $fopen("lrm_fmon.txt", "w");
    $fmonitor(fd, "m a=%0d", a);
    #1 a = 7;
    #1 a = 7;
    #1 a = 9;
    #1 $fclose(fd);
    fd = $fopen("lrm_fmon.txt", "r"); l1 = rdline(fd); l2 = rdline(fd);
    `CHK("21.3.2.fmonitor-first", l1 == "m a=1\n")
    `CHK("21.3.2.fmonitor-on-change", l2 == "m a=7\n")
    l1 = rdline(fd);
    `CHK("21.3.2.fmonitor-no-print-without-change", l1 == "m a=9\n")
    $fclose(fd);
    // 21.2.3 $monitor with a hierarchical argument
    $monitor("mon u.x=%0d", u.x);
    #1 u.x = 4;
    #1 $monitoroff;
    // 21.3.7 $ferror after a failed open
    fd = $fopen("/nonexistent_dir/none.txt", "r");
    `CHK("21.3.1.fopen-fail-zero", fd == 0)
    rc = $ferror(fd, s);
    `CHK("21.3.7.ferror-after-failure", rc != 0 && s != "")
    $finish;
  end
endmodule
module sub; integer x = 3; endmodule
