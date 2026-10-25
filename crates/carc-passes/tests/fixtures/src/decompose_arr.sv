module decompose_arr(input logic [6:0] in, input logic clk, output logic [6:0] out, output logic [6:0] out0);
  logic [6:0] arr [2];
  assign arr[0] = in;
  assign arr[1] = arr[0] + 7'd1;
  assign out = arr[1];
  assign out0 = arr[0];
endmodule
