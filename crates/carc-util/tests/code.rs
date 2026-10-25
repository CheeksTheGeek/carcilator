// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
use carc_util::Code;

#[test]
fn table_matches_v3error_h() {
    assert_eq!(Code::all().len(), 152);
    assert_eq!(Code::WIDTH.name(), "WIDTH");
    assert_eq!(Code::Unsupported.name(), "UNSUPPORTED");
    assert_eq!(Code::E_CONTASSINIT.name(), "CONTASSINIT");
    assert_eq!(Code::ZEROREPL.name(), "ZEROREPL");
    assert_eq!(Code::EC_INFO.ascii(), " INFO");
    // Names are unique.
    let mut names: Vec<_> = Code::all().iter().map(|c| c.ascii()).collect();
    names.sort_unstable();
    names.dedup();
    assert_eq!(names.len(), Code::all().len());
    // Warnings follow EC_FIRST_WARN, errors precede it.
    assert!(Code::E_UNSUPPORTED.hard_error());
    assert!(!Code::ALWCOMBORDER.hard_error());
}

#[test]
fn from_name_is_case_insensitive_and_handles_renames() {
    assert_eq!(Code::from_name("widthtrunc"), Code::WIDTHTRUNC);
    assert_eq!(Code::from_name("LITENDIAN"), Code::ASCRANGE);
    assert_eq!(Code::from_name("NOSUCH"), Code::EC_ERROR);
    assert_eq!(Code::from_name("INFO"), Code::EC_ERROR); // internal codes can't be named
}

#[test]
fn default_off_status() {
    for c in [
        Code::UNUSEDSIGNAL,
        Code::DECLFILENAME,
        Code::IMPERFECTSCH,
        Code::I_CELLDEFINE,
        Code::I_ERRORING,
        Code::ASSIGNDLY,
        Code::PINNOCONNECT,
    ] {
        assert!(c.defaults_off(), "{c}");
    }
    for c in [
        Code::WIDTH,
        Code::UNOPTFLAT,
        Code::CASEINCOMPLETE,
        Code::LATCH,
        Code::E_UNSUPPORTED,
    ] {
        assert!(!c.defaults_off(), "{c}");
    }
}

#[test]
fn delegates() {
    let mut v = vec![];
    Code::WIDTH.for_delegate_codes(|c| v.push(c));
    assert_eq!(
        v,
        [
            Code::WIDTHDIGITS,
            Code::WIDTHEXPAND,
            Code::WIDTHTRUNC,
            Code::WIDTHXZEXPAND
        ]
    );
    assert!(Code::WIDTHTRUNC.is_under(Code::WIDTH));
    assert!(Code::UNUSEDSIGNAL.is_under(Code::I_STYLE));
    assert!(Code::COVERIGN.is_under(Code::E_UNSUPPORTED));
    assert!(!Code::WIDTH.is_under(Code::WIDTHTRUNC));
    let mut n = 0;
    Code::I_LINT.for_delegate_codes(|c| {
        assert!(c.lint_error());
        n += 1;
    });
    assert_eq!(n, 20 + 26);
}

#[test]
fn classes() {
    assert!(Code::PINNOTFOUND.pretend_error() && Code::PINNOTFOUND.mention_manual());
    assert!(Code::COMBDLY.dangerous());
    assert!(Code::USERINFO.severity_info() && Code::EC_INFO.severity_info());
    assert!(Code::EC_FATALMANY.severity_fatal());
    assert!(!Code::EC_INFO.hard_error());
    assert!(Code::EC_ERROR.hard_error());
    assert!(
        Code::EC_ERROR
            .url("1.0")
            .starts_with("https://verilator.org/verilator_doc.html")
    );
    assert_eq!(
        Code::WIDTH.url("5.053"),
        "https://verilator.org/warn/WIDTH?v=5.053"
    );
}
