module t;
  function void f(); endfunction
  function void g(); endfunction
  export "DPI-C" cname = function f;
  export "DPI-C" cname = function g;
endmodule
