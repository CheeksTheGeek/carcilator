// Combinational processes whose body is not idempotent, under stores of the held value (lane v9-heldwk).
// LRM 9.4.2: an event control resumes on a *value change* of an event expression, and 9.4.2.2 adds the identifiers
// the statement reads to the list of `@*`; a store of the value a variable already holds is no event, so a process that
// counts its runs (`n = n + 1`) must not see one. The static schedule re-ran such a process whenever a mark of
// something it reads was set (an array store marks its readers without comparing the element) or its cluster ran
// (the members of a cluster run together): 102 runs against the interpreter's 1 / 27.
module tb;
  reg clk = 0;
  always #5 clk = ~clk;
  logic [7:0] s = 0;            // scalar, held store from a clocked process
  logic [7:0] v = 0;            // vector, held store of one bit
  logic [7:0] a = 0;            // changes; masked to a constant by a continuous assignment
  wire  [7:0] m = a & 8'h0;
  logic [7:0] t [0:3];          // unpacked array, held store
  bit   [7:0] u [0:3];          // two-state array, held store
  logic [7:0] w [0:3];          // array written by a combinational process, held value
  logic [7:0] ev [0:3];         // array whose element does change (every 4th clock)
  integer ns = 0, nv = 0, nm = 0, nt = 0, nu = 0, nw = 0, nc = 0, nx = 0, nf = 0, nev = 0, nq = 0, nl = 0;
  logic [7:0] rs, rv, rm, rt, ru, rw, rc, rx, rev, rl;
  reg [1:0] i = 0;
  reg [1:0] j = 0;              // an index that changes every 4th clock
  reg [1:0] div = 0;
  integer acc = 0;              // an accumulator over a changing input
  // a function with a static variable: every call counts
  function automatic int bump(input int x);
    static int calls = 0;
    calls = calls + 1;
    return calls + x;
  endfunction
  integer fr;
  initial begin
    for (int k = 0; k < 4; k++) begin t[k] = 0; u[k] = 0; ev[k] = 0; end
  end
  always @(posedge clk) begin
    s <= s;
    v[3] <= v[3];
    a <= a + 1;
    t[i] <= t[i];
    u[i] <= u[i];
    div <= div + 2'd1;
    if (div == 3) begin j <= j + 2'd1; ev[j] <= ev[j] + 8'd1; end
    i <= i + 2'd1;
  end
  always @* w[3] = w[3];
  // the counters: each reads only what is named, plus its own count
  always @* begin rs = s; ns = ns + 1; end
  always @* begin rv = v; nv = nv + 1; end
  always @* begin rm = m; nm = nm + 1; end
  always @* begin rt = t[j]; nt = nt + 1; end
  always @* begin ru = u[j]; nu = nu + 1; end
  always @* begin rw = w[j]; nw = nw + 1; end
  always @* rev = ev[1];                                      // (constant index: native wakes on that element only, see v9-heldwk.md)
  always_comb begin rc = s; nc = nc + 1; end
  always_comb begin rl = t[0]; nl = nl + 1; end
  always @* begin rx = s ^ v; nx = nx + 1; end                 // two reads
  always @* begin fr = bump(int'(s)); nf = nf + 1; end               // static state in a called function
  always @* begin if (rm != 0) acc = acc + 1; end              // never counts: m is constant
  // an output of a counting process feeds a plain comb chain and a clocked reader
  logic [7:0] fed;
  wire [7:0] fed2 = fed + 8'd1;
  always @* fed = ns[7:0];
  integer seen = 0;
  always @(posedge clk) seen <= seen + (fed2 == 8'd2);
  // a side effect in the body: printed once per change, never on a held store
  always @* $display("hv %0d", s);
  always @* $display("ha %0d", t[0]);
  initial begin
    #1000;
    $display("runs %0d %0d %0d %0d %0d %0d %0d %0d %0d", ns, nv, nm, nt, nu, nw, nc, nx, nf);
    $display("more %0d %0d acc %0d seen %0d", nl, rev, acc, seen);
    $finish;
  end
endmodule
