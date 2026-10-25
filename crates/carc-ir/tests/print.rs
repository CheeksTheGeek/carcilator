// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
use carc_ir::*;

/// module counter(input clk); logic [7:0] count; always @(posedge clk) count <= count + 1; endmodule
pub fn counter() -> Design {
    let mut d = Design::new();
    let t1 = d.types.bits(1, false, true);
    let t8 = d.types.bits(8, false, true);
    let mut def = Definition::new("counter", DefKind::Module);
    let clk = def.vars.push(Var {
        name: Symbol::new("clk"),
        ty: t1,
        kind: VarKind::Port {
            dir: PortDir::Input,
        },
        init: None,
        attrs: VarAttrs::default(),
        loc: SrcLoc::NONE,
    });
    let count = def.vars.push(Var {
        name: Symbol::new("count"),
        ty: t8,
        kind: VarKind::Variable {
            lifetime: Lifetime::Static,
        },
        init: None,
        attrs: VarAttrs::default(),
        loc: SrcLoc::NONE,
    });
    let mut b = BodyBuilder::new(&mut d.types);
    let c = b.read(Place::Var(count), t8);
    let one = b.uint(8, 1);
    let s = b.bin(BinOp::Add, c, one);
    b.nba(Place::Var(count), s);
    b.ret(None);
    let body = def.bodies.push(b.finish());
    def.procs.push(Process {
        kind: ProcKind::Always,
        sens: Sensitivity::Explicit(EventExpr {
            terms: vec![EventTerm {
                edge: Edge::Pos,
                place: Place::Var(clk),
                iff: None,
            }],
        }),
        body,
        loc: SrcLoc::NONE,
    });
    let did = d.defs.push(def);
    let inst = d.insts.push(Instance {
        name: Symbol::new("top"),
        def: did,
        parent: None,
        children: vec![],
        ports: vec![],
        loc: SrcLoc::NONE,
    });
    d.tops.push(inst);
    d
}

#[test]
fn print_roundtrip_counter() {
    let d = counter();
    verify(&d).expect("counter verifies");
    let text = print(&d);
    // Stable: printing twice, and printing an identical rebuild, give identical text.
    assert_eq!(text, print(&d));
    assert_eq!(text, print(&counter()));
    let expect = "\
design timescale=1ps/1ps
  t0 = bits<1,u,4s>
  t1 = bits<8,u,4s>
  t2 = bits<8,u,2s>
  t3 = void
def0 counter module unit=1ps prec=1ps
  v0 clk : t0 port(input)
  v1 count : t1 var(static)
  p0 Always sens=explicit(posedge v0) body=body0
  body0: entry=bb0
    bb0:
      %0 : t1 = read v1
      %1 : t2 = const 8'h01
      %2 : t1 = add %0, %1
      write[nba] v1, %2
      return
inst0 top : def0 parent=- children=[]
tops [inst0]
";
    assert_eq!(text, expect);
}
