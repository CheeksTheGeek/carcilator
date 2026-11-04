// A cross-coupled NOR latch whose two halves are comb blocks that use private temporaries the way
// OpenTitan's flash_mp_data_region_sel and dm_csrs do: a packed struct assigned '0 and then set by
// field and read back by field (`st = '0; st.a = ~(r | qn); q = st.a`), and a module-level array
// written and read back in one counted-loop iteration next to a call of a pure function
// (`tmp[i] = s; qv[i] = nor1(tmp[i], q)`). Both are temporaries (every read follows a write on
// every path of one activation), so both halves are idempotent and the loop is static (settled).
// The set and reset are comb logic of a Gray-code counter: one source bit moves per clock.
module t;
  typedef struct packed {
    logic [2:0] pad;
    logic       a;
    logic [3:0] rest;
  } st_t;
  reg clk = 0;
  reg [3:0] g = 0;
  reg [3:0] cnt = 0;
  reg [31:0] sum = 0;
  wire s_c = g[0] & g[1];
  wire r_c = g[2] & g[3];
  logic q, qn;
  logic [1:0] tmp;
  logic [1:0] qv;
  st_t st;
  function automatic logic nor1(input logic a, input logic b);
    return ~(a | b);
  endfunction
  always_comb begin
    st = '0;
    st.rest = {3'b0, r_c};
    st.a = ~(st.rest[0] | qn);
    q = st.a;
  end
  always_comb begin
    for (int i = 0; i < 2; i++) begin
      tmp[i] = s_c;
      qv[i] = nor1(tmp[i], q);
    end
    qn = qv[0];
  end
  always #5 clk = ~clk;
  always @(posedge clk) begin
    cnt <= cnt + 4'd1;
    g <= (cnt + 4'd1) ^ ((cnt + 4'd1) >> 1);
    sum <= sum * 31 + {30'b0, q, qn};
    if (cnt == 15) begin
      $display("sum=%h q=%b qn=%b", sum, q, qn);
      $finish;
    end
  end
endmodule
