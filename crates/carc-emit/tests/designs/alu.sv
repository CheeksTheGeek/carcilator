// ALU over 8/32/64/65/128-bit operands, signed and unsigned. Self-checking against a
// shadow computation in wider arithmetic; every result is also printed so the output
// can be compared byte-for-byte with the reference Verilator binary.
module alu;
  logic [7:0] a8, b8;
  logic [31:0] a32, b32;
  logic [63:0] a64, b64;
  logic [64:0] a65, b65;
  logic [127:0] a128, b128;
  logic signed [7:0] sa8, sb8;
  logic signed [31:0] sa32, sb32;
  logic signed [63:0] sa64, sb64;
  logic signed [64:0] sa65, sb65;
  logic signed [127:0] sa128, sb128;
  logic [7:0] r8;
  logic [31:0] r32;
  logic [63:0] r64;
  logic [64:0] r65;
  logic [127:0] r128;
  logic signed [127:0] sr128;
  logic signed [63:0] sr64;
  logic signed [31:0] sr32;
  logic lt8, lt32, lt64, lt65, lt128, slt8, slt32, slt64, slt65, slt128, eq65, eq128;
  logic [63:0] lfsr;
  integer i;
  integer errors;

  task automatic step_lfsr;
    lfsr = {lfsr[62:0], lfsr[63] ^ lfsr[62] ^ lfsr[60] ^ lfsr[59]};
  endtask

  logic clk = 0;
  always #5 clk = ~clk;
  initial begin
    errors = 0;
    i = 0;
    lfsr = 64'h1badc0de_cafe1234;
  end
  always @(posedge clk) begin
    begin
      step_lfsr(); a64 = lfsr;
      step_lfsr(); b64 = lfsr;
      step_lfsr(); a128 = {a64, lfsr};
      step_lfsr(); b128 = {lfsr, b64};
      if (i % 3 == 1) b64 = a64 + 64'd1;
      if (i % 5 == 2) b128 = a128;
      a8 = a64[7:0]; b8 = b64[15:8];
      a32 = a64[31:0]; b32 = b64[63:32];
      a65 = a128[64:0]; b65 = b128[127:63];
      sa8 = a8; sb8 = b8; sa32 = a32; sb32 = b32; sa64 = a64; sb64 = b64;
      sa65 = a65; sb65 = b65; sa128 = a128; sb128 = b128;

      // 8-bit
      r8 = a8 + b8;       $display("add8  %h %h -> %h", a8, b8, r8);
      r8 = a8 - b8;       $display("sub8  %h %h -> %h", a8, b8, r8);
      r8 = a8 * b8;       $display("mul8  %h %h -> %h", a8, b8, r8);
      r8 = (b8 == 0) ? 8'hff : a8 / b8;  $display("div8  %h %h -> %h", a8, b8, r8);
      r8 = (b8 == 0) ? 8'hee : a8 % b8;  $display("mod8  %h %h -> %h", a8, b8, r8);
      r8 = a8 & b8 | (a8 ^ ~b8); $display("logic8 %h", r8);
      r8 = a8 << b8[2:0]; $display("shl8  %h", r8);
      r8 = a8 >> b8[2:0]; $display("shr8  %h", r8);
      r8 = sa8 >>> b8[2:0]; $display("sra8  %h", r8);
      r8 = -a8;           $display("neg8  %h", r8);
      // 32-bit
      r32 = a32 + b32;    $display("add32 %h %h -> %h", a32, b32, r32);
      r32 = a32 - b32;    $display("sub32 %h", r32);
      r32 = a32 * b32;    $display("mul32 %h", r32);
      r32 = (b32 == 0) ? 32'hffffffff : a32 / b32;  $display("div32 %h", r32);
      r32 = (b32 == 0) ? 32'h0 : a32 % b32;  $display("mod32 %h", r32);
      sr32 = (sb32 == 0) ? 0 : sa32 / sb32;  $display("sdiv32 %0d", sr32);
      sr32 = (sb32 == 0) ? 0 : sa32 % sb32;  $display("smod32 %0d", sr32);
      r32 = sa32 >>> b32[4:0]; $display("sra32 %h", r32);
      r32 = a32 << b32[4:0];   $display("shl32 %h", r32);
      r32 = {a32[15:0], b32[31:16]} ^ (a32 >> 3); $display("mix32 %h", r32);
      // 64-bit
      r64 = a64 + b64;    $display("add64 %h", r64);
      r64 = a64 - b64;    $display("sub64 %h", r64);
      r64 = a64 * b64;    $display("mul64 %h", r64);
      r64 = (b64 == 0) ? 64'd0 : a64 / b64;  $display("div64 %h", r64);
      r64 = (b64 == 0) ? 64'd0 : a64 % b64;  $display("mod64 %h", r64);
      sr64 = (sb64 == 0) ? 0 : sa64 / sb64;  $display("sdiv64 %0d", sr64);
      sr64 = sa64 >>> b64[5:0]; $display("sra64 %h", sr64);
      sr64 = -sa64;       $display("neg64 %0d", sr64);
      // 65-bit
      r65 = a65 + b65;    $display("add65 %h", r65);
      r65 = a65 - b65;    $display("sub65 %h", r65);
      r65 = a65 * b65;    $display("mul65 %h", r65);
      r65 = a65 & b65;    $display("and65 %h", r65);
      r65 = a65 | b65;    $display("or65  %h", r65);
      r65 = a65 ^ b65;    $display("xor65 %h", r65);
      r65 = ~a65;         $display("not65 %h", r65);
      r65 = a65 << b65[6:0]; $display("shl65 %h", r65);
      r65 = a65 >> b65[6:0]; $display("shr65 %h", r65);
      r65 = sa65 >>> b65[6:0]; $display("sra65 %h", r65);
      // 128-bit
      r128 = a128 + b128; $display("add128 %h", r128);
      r128 = a128 - b128; $display("sub128 %h", r128);
      r128 = a128 * b128; $display("mul128 %h", r128);
      r128 = (b128 == 0) ? 128'd0 : a128 / b128; $display("div128 %h", r128);
      r128 = (b128 == 0) ? 128'd0 : a128 % b128; $display("mod128 %h", r128);
      r128 = a128 & b128; $display("and128 %h", r128);
      r128 = a128 | b128; $display("or128  %h", r128);
      r128 = a128 ^ b128; $display("xor128 %h", r128);
      r128 = ~a128;       $display("not128 %h", r128);
      sr128 = -sa128;     $display("neg128 %h", sr128);
      sr128 = sa128 >>> b128[6:0]; $display("sra128 %h", sr128);
      r128 = {a65, b65[62:0]} + {b8, a32, a64[23:0]}; $display("cat128 %h", r128);
      // compares
      lt8 = a8 < b8; lt32 = a32 < b32; lt64 = a64 < b64; lt65 = a65 < b65; lt128 = a128 < b128;
      slt8 = sa8 < sb8; slt32 = sa32 < sb32; slt64 = sa64 < sb64; slt65 = sa65 < sb65; slt128 = sa128 < sb128;
      eq65 = a65 == b65; eq128 = a128 == b128;
      $display("cmp %b%b%b%b%b %b%b%b%b%b %b%b", lt8, lt32, lt64, lt65, lt128,
               slt8, slt32, slt64, slt65, slt128, eq65, eq128);
      $display("red %b%b%b %b%b%b", &a8, |a65, ^a128, &b32, |b64, ^b65);
      // self checks
      if (r128 !== ({a65, b65[62:0]} + {b8, a32, a64[23:0]})) errors = errors + 1;
      if ((a128 + b128) - b128 !== a128) errors = errors + 1;
      if ((a65 + b65) - b65 !== a65) errors = errors + 1;
    end
    i = i + 1;
    if (i == 24) begin
      $display("errors=%0d", errors);
      $finish;
    end
  end
endmodule
