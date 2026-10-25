// Members of a packed union, read and written through nested struct fields (Vortex op_args_t).
module packed_union_member;
  typedef struct packed { logic use_imm; logic [2:0] xtype; logic [3:0] imm; } alu_t;
  typedef struct packed { logic [4:0] pad; logic [2:0] frm; } fpu_t;
  typedef union packed { alu_t alu; fpu_t fpu; logic [7:0] raw; } args_t;
  args_t a;
  initial begin
    a = '0;
    a.alu.xtype = 3'd5;
    a.alu.imm = 4'hA;
    $display("%b raw=%h frm=%0d", a, a.raw, a.fpu.frm);
    a.fpu.frm = 3'd2;
    a.alu.use_imm = 1'b1;
    $display("%b imm=%h x=%0d", a, a.alu.imm, a.alu.xtype);
    a.raw = 8'h3C;
    $display("alu.imm=%h fpu.pad=%b", a.alu.imm, a.fpu.pad);
    $finish;
  end
endmodule
