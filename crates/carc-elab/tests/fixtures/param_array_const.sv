// Unpacked-array parameters: read whole, indexed in a function, passed down as a parameter.
module sub #(
    parameter int ARR[0:3] = '{0, 0, 0, 0}
) (
    output int o
);
  assign o = ARR[1] + ARR[3];
endmodule

module t;
  localparam logic [4:0] LUT[7:0] = '{5'd0, 5'd1, 5'd2, 5'd3, 5'd4, 5'd5, 5'd6, 5'd7};
  localparam int UP[2:4] = '{10, 20, 30};
  function automatic logic [4:0] lut(logic [2:0] idx);
    return LUT[idx];
  endfunction
  int o;
  sub #(.ARR('{1, 2, 3, 4})) u (.o(o));
  initial begin
    #1;
    $display("lut=%0d %0d %0d", lut(3'd0), lut(3'd5), lut(3'd7));
    $display("up=%0d %0d %0d", UP[2], UP[3], UP[4]);
    $display("o=%0d", o);
    $finish;
  end
endmodule
