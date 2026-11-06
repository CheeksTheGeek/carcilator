// Many inputs that event-driven code stores to and static logic reads: the dirty list visits
// them through the dispatch of `dirty_scan` (a decision tree, not one `match` of every arm).
module tb;
  reg clk = 0;
  reg [7:0] i0, i1, i2, i3, i4, i5, i6, i7, i8, i9, i10, i11, i12, i13, i14, i15, i16, i17, i18, i19;
  reg [15:0] acc = 0;
  wire [15:0] sum = i0 + i1 + i2 + i3 + i4 + i5 + i6 + i7 + i8 + i9 + i10 + i11 + i12 + i13 + i14 + i15 + i16 + i17 + i18 + i19;
  always #5 clk = ~clk;
  always @(posedge clk) acc <= acc + sum;
  initial begin
    {i0, i1, i2, i3, i4, i5, i6, i7, i8, i9, i10, i11, i12, i13, i14, i15, i16, i17, i18, i19} = 0;
    #1 i0 = 3;
    #1 i1 = 10;
    #1 i2 = 17;
    #1 i3 = 24;
    #1 i4 = 31;
    #1 i5 = 38;
    #1 i6 = 45;
    #1 i7 = 52;
    #1 i8 = 59;
    #1 i9 = 66;
    #1 i10 = 73;
    #1 i11 = 80;
    #1 i12 = 87;
    #1 i13 = 94;
    #1 i14 = 101;
    #1 i15 = 108;
    #1 i16 = 115;
    #1 i17 = 122;
    #1 i18 = 129;
    #1 i19 = 136;
    #1 i0 = i0 + 8'd1;
    #1 i1 = i1 + 8'd2;
    #1 i2 = i2 + 8'd3;
    #1 i3 = i3 + 8'd4;
    #1 i4 = i4 + 8'd5;
    #1 i5 = i5 + 8'd6;
    #1 i6 = i6 + 8'd7;
    #1 i7 = i7 + 8'd8;
    #1 i8 = i8 + 8'd9;
    #1 i9 = i9 + 8'd10;
    #1 i10 = i10 + 8'd11;
    #1 i11 = i11 + 8'd12;
    #1 i12 = i12 + 8'd13;
    #1 i13 = i13 + 8'd14;
    #1 i14 = i14 + 8'd15;
    #1 i15 = i15 + 8'd16;
    #1 i16 = i16 + 8'd17;
    #1 i17 = i17 + 8'd18;
    #1 i18 = i18 + 8'd19;
    #1 i19 = i19 + 8'd20;
    #20;
    $display("acc=%0d sum=%0d", acc, sum);
    $finish;
  end
endmodule
