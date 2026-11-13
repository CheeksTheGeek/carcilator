// A function whose parameter is a wide configuration struct (CVA6's `ariane_cfg_t`, 3104 bits here) called with an
// elaboration constant (lane v9-opx): the constant is bound into a copy of the function, so the four-state unit that
// calls it is static at the LRM default as in two-state. An X or Z in the other argument still gives X (LRM 11.4.4).
package cfgpkg;
  typedef struct packed {
    int unsigned n;
    logic [15:0][63:0] base;
    logic [15:0][63:0] len;
    logic [15:0][63:0] attr;
  } cfg_t;

  function automatic cfg_t mk(int unsigned which);
    cfg_t c;
    c = '0;
    c.n = which;
    c.base[0] = 64'h0000_1000; c.len[0] = 64'h100; c.attr[0] = 64'd1;
    c.base[1] = 64'h8000_0000; c.len[1] = 64'h1000; c.attr[1] = 64'd0;
    c.base[2] = 64'hffff_ffff_ffff_f000; c.len[2] = 64'h2000; c.attr[2] = 64'd1;
    return c;
  endfunction

  function automatic logic one(cfg_t cfg, logic [63:0] addr, int unsigned k);
    return (addr >= cfg.base[k]) && (addr < (65'(cfg.base[k]) + cfg.len[k]));
  endfunction

  function automatic logic inside_regions(cfg_t cfg, logic [63:0] addr);
    logic [15:0] pass;
    pass = '0;
    for (int unsigned k = 0; k < cfg.n; k++) pass[k] = one(cfg, addr, k);
    return |pass;
  endfunction

  function automatic logic attr_of(cfg_t cfg, logic [63:0] addr);
    logic r;
    r = 1'b0;
    for (int unsigned k = 0; k < cfg.n; k++) if (one(cfg, addr, k) && cfg.attr[k][0]) r = 1'b1;
    return r;
  endfunction
endpackage

module tb;
  import cfgpkg::*;
  localparam cfg_t CFG3 = mk(3);
  localparam cfg_t CFG1 = mk(1);
  logic [63:0] addr;
  logic [7:0] cnt;
  wire hit3 = inside_regions(CFG3, addr);
  wire hit1 = inside_regions(CFG1, addr);
  wire at3 = attr_of(CFG3, addr);
  always_comb cnt = {5'b0, hit3, hit1, at3};

  task show;
    #1 $display("addr=%h hit3=%b hit1=%b at3=%b cnt=%b", addr, hit3, hit1, at3, cnt);
  endtask

  initial begin
    addr = 64'h0; show;
    addr = 64'h1000; show;
    addr = 64'h10ff; show;
    addr = 64'h1100; show;
    addr = 64'h8000_0fff; show;
    addr = 64'h8000_1000; show;
    addr = 64'hffff_ffff_ffff_f800; show;
    addr = 64'hffff_ffff_ffff_ffff; show;
    addr = 64'h0000_0000_0000_x000; show;
    addr = 64'hz000_0000_0000_1000; show;
    addr = 64'h1000; show;
    $finish;
  end
endmodule
