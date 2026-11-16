// lane v9-gnet2 (element forwarding): NVDLA's NV_DW02_tree (module-scope `integer` loop counters, constant-control loops) in the four-state default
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



// the previous evaluation's element is read before the body stores to it: it must still read the stored state
module rbw(input [7:0] d, output reg [7:0] o);
  reg [7:0] m [3:0];
  integer i;
  always @(d) begin
    o = m[2];
    for (i = 0; i < 4; i = i + 1) m[i] = d ^ i[7:0];
  end
endmodule

// a partial write to an element between its store and its load
module part(input [7:0] d, output reg [7:0] o);
  reg [7:0] m [3:0];
  integer i;
  always @(d) begin
    for (i = 0; i < 4; i = i + 1) m[i] = d + i[7:0];
    m[1][3:0] = 4'hf;
    o = m[1] ^ m[2];
  end
endmodule

// a run-time index (possibly unknown) between the stores and the loads, and a load with an unknown index
module dyn(input [7:0] d, input [1:0] s, output reg [7:0] o, output reg [7:0] p, output reg [7:0] q);
  reg [7:0] m [3:0];
  integer i;
  always @(d or s) begin
    for (i = 0; i < 4; i = i + 1) m[i] = d + i[7:0];
    m[s] = 8'h55;
    o = m[1];
    p = m[3];
    q = m[s];
  end
endmodule

// one element is read by another process (a continuous assignment), the others by nobody: only element 2 keeps its stores
module obs(input [7:0] d, output [7:0] o);
  reg [7:0] m [3:0];
  integer i;
  always @(d) for (i = 0; i < 4; i = i + 1) m[i] = (i == 1) ? {d[7:1], 1'bx} : d * (i[7:0] + 8'd1);
  assign o = m[2];
endmodule

// an element read through an event control of another process: nothing is dropped
module obe(input [7:0] d, output reg [7:0] o);
  reg [7:0] m [3:0];
  integer i;
  always @(d) for (i = 0; i < 4; i = i + 1) m[i] = d ^ (8'd3 * i[7:0]);
  always @(m[3]) o = m[3] + 8'd1;
endmodule

// the array is named hierarchically by the test bench: its stores stay
// (`m` and `a6` are the variables 5 and 6 of this module, like `input_array` and `temp_array` of the tree: a hierarchical name must keep
// only its own module's variable)
module hr(input [7:0] d);
  reg [7:0] a1, a2, a3, a4;
  reg [7:0] m [3:0];
  reg [7:0] a6;
  integer i;
  always @(d) begin a1 = d; a2 = ~d; a3 = d; a4 = d; a6 = d + 8'd9; for (i = 0; i < 4; i = i + 1) m[i] = d - i[7:0]; end
endmodule

// a loop whose trip count depends on data stays a loop
module dloop(input [7:0] n, input [31:0] d, output reg [31:0] acc);
  integer k;
  always @(n or d) begin
    acc = 32'd0;
    for (k = 0; k < n; k = k + 1) acc = acc + (d >> k);
  end
endmodule

module tb;
  reg [287:0] inp;
  reg [7:0] d;
  reg [1:0] s;
  reg [7:0] n;
  reg [31:0] dd;
  wire [35:0] o0, o1;
  wire [7:0] r_o, p_o, d_o, d_p, d_q, ob_o, oe_o;
  wire [31:0] a;
  NV_DW02_tree #(.num_inputs(8), .input_width(36)) u(.INPUT(inp), .OUT0(o0), .OUT1(o1));
  rbw u_rbw(.d(d), .o(r_o));
  part u_part(.d(d), .o(p_o));
  dyn u_dyn(.d(d), .s(s), .o(d_o), .p(d_p), .q(d_q));
  obs u_obs(.d(d), .o(ob_o));
  obe u_obe(.d(d), .o(oe_o));
  hr u_hr(.d(d));
  dloop dl(.n(n), .d(dd), .acc(a));
  integer t;
  reg [63:0] lf;
  initial begin
    lf = 64'h1234_5678_9abc_def1;
    inp = '0; n = 0; dd = 0; d = 8'h11; s = 0;
    for (t = 0; t < 48; t++) begin
      #1;
      lf = {lf[62:0], lf[63]^lf[62]^lf[60]^lf[59]};
      n = lf[3:0];
      dd = lf[40:9];
      d = lf[47:40];
      s = lf[5:4];
      // an unknown bit and a high-impedance bit in the data, an unknown index, then known again
      if (t == 13) inp = {inp[287:1], 1'bx};
      else if (t == 14) inp = {inp[287:2], 1'bz, inp[0]};
      else if (t == 25) dd = {dd[31:1], 1'bx};
      else inp = {inp[251:0], lf[35:0]} ^ {8{lf[35:0]}};
      if (t == 17) d = {d[7:1], 1'bx};
      if (t == 21) s = 2'bx1;
      if (t == 30) s = 2'b1z;
      #1 $display("%0d %h %h %h | %h %h %h %h %h | %h %h %h | %h %h %h %h", t, o0, o1, a, d, r_o, p_o, d_o, d_p, d_q, ob_o, oe_o, u_hr.m[0], u_hr.m[1], u_hr.m[3], u_hr.a6);
    end
    $finish;
  end
endmodule
