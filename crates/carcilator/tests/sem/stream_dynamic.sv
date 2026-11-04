// Streaming operators with dynamically sized operands (IEEE 1800-2023 11.4.14): queues, dynamic
// arrays and strings on either side, fixed targets taking their width from the stream.
module t;
  bit arr[];
  bit [1:0] arr2[$];
  bit [7:0] bytes[$];
  bit [3:0] nib[];
  bit [5:0] bit6, ans;
  bit [15:0] w16;
  byte sa, sb;
  string s, q[$];
  initial begin
    bit6 = 6'b111000;
    {>>bit{arr}} = bit6;
    if (arr.size() != 6 || arr[0] != 1 || arr[2] != 1 || arr[3] != 0) $display("FAIL unpack bit");
    ans = {>>bit{arr}};
    if (ans != bit6) $display("FAIL repack %b", ans);
    {<<bit{arr}} = bit6;                       // reversed
    if (arr[0] != 0 || arr[5] != 1) $display("FAIL reverse unpack");
    ans = {<<bit{arr}};
    if (ans != bit6) $display("FAIL reverse repack %b", ans);
    {>>bit[1:0]{arr2}} = bit6;
    if (arr2.size() != 3 || arr2[0] != 3 || arr2[1] != 2 || arr2[2] != 0) $display("FAIL 2-bit elements");
    // bytes: {<<8{}} swaps byte order
    w16 = 16'hA1B2;
    {>>{bytes}} = w16;
    if (bytes.size() != 2 || bytes[0] != 8'hA1 || bytes[1] != 8'hB2) $display("FAIL bytes");
    w16 = {<<8{bytes}};
    if (w16 != 16'hB2A1) $display("FAIL byte swap %h", w16);
    // fixed targets then a dynamic one takes the rest
    {>>{sa, sb, nib}} = 32'h12_34_5678;
    if (sa != 8'h12 || sb != 8'h34 || nib.size() != 4 || nib[0] != 5 || nib[3] != 8) $display("FAIL mixed");
    // strings
    q = '{"ab", "c", ""};
    s = {>>{q}};
    if (s != "abc") $display("FAIL string stream '%s'", s);
    $display("PASS");
    $finish;
  end
endmodule
