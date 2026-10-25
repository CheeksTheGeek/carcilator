// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
use carc_util::{FileLineId, FileLineTable};

#[test]
fn intern_dedups_and_ascii_uses_last_line_first_col() {
    let mut t = FileLineTable::new();
    let a = t.intern("a.v", 3, 5, 4, 9);
    let b = t.intern("a.v", 3, 5, 4, 9);
    let c = t.intern("b.v", 3, 5, 4, 9);
    assert_eq!(a, b);
    assert_ne!(a, c);
    assert_eq!(t.ascii(a), "a.v:4:5");
    assert_eq!(t.ascii(c), "b.v:4:5");
    assert_eq!(t.filename(a), "a.v");
    assert_eq!(t.ascii_line_col(a), "3-4:5-9[ct0+0]");
    assert_eq!(t.last_lineno(FileLineId::NONE), 0);
}
