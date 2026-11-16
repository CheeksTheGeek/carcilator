// lane v9-gnet: NVDLA's NV_DW02_tree (module-scope `integer` loop counters, constant-control loops) in the four-state default
module NV_DW02_tree( INPUT, OUT0, OUT1 );
parameter num_inputs = 8;
parameter input_width = 8;
input [num_inputs*input_width-1 : 0] INPUT;
output [input_width-1:0] OUT0, OUT1;
reg [input_width-1 : 0] input_array [num_inputs-1 : 0];
reg [input_width-1 : 0] temp_array [num_inputs-1 : 0];
reg [input_width-1 : 0] input_slice;
integer num_in;
integer i, j;
always @ (INPUT) begin
    for (i=0 ; i < num_inputs ; i=i+1) begin
        for (j=0 ; j < input_width ; j=j+1) begin
            input_slice[j] = INPUT[i*input_width+j];
        end
        input_array[i] = input_slice;
    end
    for (num_in = num_inputs; num_in > 2 ; num_in = num_in - (num_in/3)) begin
        for (i=0 ; i < (num_in/3) ; i = i+1) begin
            temp_array[i*2] = input_array[i*3] ^ input_array[i*3+1] ^ input_array[i*3+2];
            temp_array[i*2+1] = ((input_array[i*3] & input_array[i*3+1]) |(input_array[i*3+1] & input_array[i*3+2]) | (input_array[i*3] & input_array[i*3+2])) << 1;
        end
        if ((num_in % 3) > 0) begin
            for (i=0 ; i < (num_in % 3) ; i = i + 1)
                temp_array[2 * (num_in/3) + i] = input_array[3 * (num_in/3) + i];
        end
        for (i=0 ; i < num_in ; i = i + 1)
             input_array[i] = temp_array[i];
    end
end
assign OUT0 = input_array[0];
assign OUT1 = input_array[1];
endmodule


// a loop whose trip count depends on data stays a loop (the unroller leaves it as written)
module dloop(input [7:0] n, input [31:0] d, output reg [31:0] acc);
  integer k;
  always @(n or d) begin
    acc = 32'd0;
    for (k = 0; k < n; k = k + 1) acc = acc + (d >> k);
  end
endmodule

module tb;
  reg clk = 0;
  reg [287:0] inp;
  reg [7:0] n;
  reg [31:0] d;
  wire [35:0] o0, o1;
  wire [31:0] a;
  NV_DW02_tree #(.num_inputs(8), .input_width(36)) u(.INPUT(inp), .OUT0(o0), .OUT1(o1));
  dloop dl(.n(n), .d(d), .acc(a));
  integer t;
  reg [63:0] lf;
  initial begin
    lf = 64'h1234_5678_9abc_def1;
    inp = '0; n = 0; d = 0;
    for (t = 0; t < 40; t++) begin
      #1 clk = ~clk;
      lf = {lf[62:0], lf[63]^lf[62]^lf[60]^lf[59]};
      n = lf[3:0];
      d = lf[40:9];
      // an unknown bit and a high-impedance bit in the data, then known again
      if (t == 13) inp = {inp[287:1], 1'bx};
      else if (t == 14) inp = {inp[287:2], 1'bz, inp[0]};
      else if (t == 25) d = {d[31:1], 1'bx};
      else inp = {inp[251:0], lf[35:0]} ^ {8{lf[35:0]}};
      #1 $display("%0d %h %h %h", t, o0, o1, a);
    end
    $finish;
  end
endmodule
