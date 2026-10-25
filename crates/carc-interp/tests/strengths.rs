// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Drive strengths on continuous assignments and `pullup`/`pulldown` (LRM 28.11-28.12).
mod common;
use carc_interp::{ExitStatus, RtOptions};
use carc_ir::Strength::*;
use carc_ir::*;
use common::run;

/// value of a one-bit constant: '0', '1', 'z' or 'x'
fn bit1(c: char) -> Const {
    let (v, u) = match c {
        '0' => (0, 0),
        '1' => (1, 0),
        'x' => (0, 1),
        _ => (1, 1),
    };
    Const::Bits(ConstBits {
        width: 1,
        signed: false,
        value: vec![v],
        unknown: vec![u],
    })
}

#[test]
fn strength_resolution() {
    let mut d = Design::new();
    let l1 = d.types.bits(1, false, true);
    let mut def = Definition::new("t", DefKind::Module);
    let st = |zero, one| DriveStrength { zero, one };
    // (name, drivers as (value, strength0, strength1), expected)
    #[allow(clippy::type_complexity)]
    let cases: Vec<(&str, Vec<(char, DriveStrength)>, char)> = vec![
        // strong beats weak
        (
            "sw",
            vec![('1', st(Strong, Strong)), ('0', st(Weak, Weak))],
            '1',
        ),
        // equal strength, opposite values: x
        (
            "ss",
            vec![('1', st(Strong, Strong)), ('0', st(Strong, Strong))],
            'x',
        ),
        // pullup with a tri-stated driver gives the pulled value ...
        (
            "pz",
            vec![('1', st(Pull, Pull)), ('z', st(Strong, Strong))],
            '1',
        ),
        // ... and a strong driver overrides it
        (
            "p0",
            vec![('1', st(Pull, Pull)), ('0', st(Strong, Strong))],
            '0',
        ),
        // pulldown and pullup together fight at equal strength
        (
            "pp",
            vec![('1', st(Pull, Pull)), ('0', st(Pull, Pull))],
            'x',
        ),
        // supply beats strong
        (
            "sup",
            vec![('1', st(Strong, Strong)), ('0', st(Supply, Supply))],
            '0',
        ),
        // a highz side drives nothing: (strong0, highz1) driving 1 leaves the net to the other
        (
            "hz",
            vec![('1', st(Strong, HighZ)), ('0', st(Weak, Weak))],
            '0',
        ),
        ("hz2", vec![('1', st(Strong, HighZ))], 'z'),
        // an unknown at the strongest level dominates weaker values
        (
            "xs",
            vec![('x', st(Strong, Strong)), ('1', st(Weak, Weak))],
            'x',
        ),
        // default strength for an unlisted assignment is strong
        (
            "dflt",
            vec![('1', DriveStrength::STRONG), ('0', st(Pull, Pull))],
            '1',
        ),
    ];
    let mut nets = Vec::new();
    for (name, drivers, want) in &cases {
        let n = def.vars.push(Var {
            name: Symbol::new(name),
            ty: l1,
            kind: VarKind::Net {
                kind: NetKind::Wire,
                resolution: Resolution::Wire,
            },
            init: None,
            attrs: VarAttrs::default(),
            loc: SrcLoc::NONE,
        });
        nets.push((n, *want));
        for (c, ds) in drivers {
            let mut b = BodyBuilder::new(&mut d.types);
            let v = b.konst(l1, bit1(*c));
            b.assign(Place::Var(n), v);
            b.ret(None);
            let body = def.bodies.push(b.finish());
            let pid = def.procs.push(Process {
                kind: ProcKind::ContAssign,
                sens: Sensitivity::None,
                body,
                loc: SrcLoc::NONE,
            });
            if *name != "dflt" || *ds != DriveStrength::STRONG {
                def.drives.push((pid, *ds));
            }
        }
    }
    let mut b = BodyBuilder::new(&mut d.types);
    let one = b.uint(32, 1);
    let next = b.new_block();
    b.delay(one, next);
    b.switch_to(next);
    for (i, (n, _)) in nets.iter().enumerate() {
        let r = b.read(Place::Var(*n), l1);
        b.display(DisplayKind::Display, &format!("{i}=%b"), &[r]);
    }
    b.ret(None);
    let body = def.bodies.push(b.finish());
    def.procs.push(Process {
        kind: ProcKind::Initial,
        sens: Sensitivity::None,
        body,
        loc: SrcLoc::NONE,
    });
    let did = d.defs.push(def);
    let inst = d.insts.push(Instance {
        name: Symbol::new("t"),
        def: did,
        parent: None,
        children: vec![],
        ports: vec![],
        loc: SrcLoc::NONE,
    });
    d.tops.push(inst);
    verify(&d).expect("verifies");
    let (status, out) = run(&d, RtOptions::default());
    assert_eq!(status, ExitStatus::Quiescent);
    let want: String = nets
        .iter()
        .enumerate()
        .map(|(i, (_, w))| format!("{i}={w}\n"))
        .collect();
    assert_eq!(out, want);
}
