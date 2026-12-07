// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Bit level facts of the UPIU header (JESD220 10.6.2: IID in byte 4 bits 7:4, EXT_IID in byte 7 / byte 5 bits 7:4, the Flags byte of Tables 10.14,
//! 10.15, 10.22, 10.24), the Command Descriptor Block size (16 bytes), the word view of the link, the sparse host memory and the SHA-256 / HMAC
//! algorithms of FIPS 180-4 / RFC 2104 at the sizes where the padding and the key handling change.
use ufs::mem::Mem;
use ufs::sha::{hmac_sha256, sha256};
use ufs::upiu::{from_words, to_words, Upiu};

fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

#[test]
fn initiator_id_nibbles_do_not_touch_their_neighbours() {
    for iid in 0..16u8 {
        for ext in 0..16u8 {
            for code in [0x01u8, 0x21] {
                let mut u = Upiu::new(code, 0, 0);
                u.b4 = 0x0f;
                u.b5 = 0x0f;
                u.b7 = 0x0f;
                u.set_iid(iid, ext);
                assert_eq!((u.iid(), u.ext_iid()), (iid, ext), "code {code:02x}");
                assert_eq!(u.b4 & 0x0f, 0x0f, "the Command Set Type nibble is kept");
                if code == 0x21 {
                    assert_eq!((u.b5 & 0x0f, u.b7), (0x0f, 0x0f), "a UPIU from the target keeps byte 7");
                } else {
                    assert_eq!((u.b5, u.b7 & 0x0f), (0x0f, 0x0f), "a UPIU from the initiator keeps byte 5");
                }
            }
        }
    }
    let mut u = Upiu::new(0x01, 0, 0);
    u.b4 = 0xf5;
    assert_eq!(u.cmd_set_type(), 5);
    assert_eq!(u.iid(), 0xf);
}

#[test]
fn header_bytes_copied_into_the_answers_keep_exactly_their_bits() {
    let mut cmd = Upiu::command(1, 0, true, true, 0, &[0]);
    cmd.b4 = 0xff;
    cmd.b5 = 0xff;
    cmd.b7 = 0xff;
    let r = Upiu::response(&cmd, 0, false, false, 0, None);
    assert_eq!((r.b4, r.b5), (0xff, 0xf0), "RESPONSE: byte 4 as received, EXT_IID of byte 7 into byte 5");
    for u in [Upiu::data_in(&cmd, 0, &[]), Upiu::rtt(&cmd, 0, 0), Upiu::tm_resp(&cmd, 0)] {
        assert_eq!((u.b4, u.b5), (0xf0, 0xf0), "code {:02x}", u.code());
    }
    let t = Upiu::tm_req(1, 0, 1, 0, 0, 0);
    let mut t = t;
    t.b4 = 0xff;
    t.b7 = 0xff;
    assert_eq!(Upiu::tm_resp(&t, 0).b4, 0xf0);
    let rj = Upiu::reject(&cmd, 1);
    assert_eq!((rj.b4, rj.b5), (0xf0, 0xf0), "REJECT of a UPIU from the initiator");
    let mut from_t = Upiu::new(0x21, 0, 0);
    from_t.b4 = 0xff;
    from_t.b5 = 0xff;
    from_t.b7 = 0;
    assert_eq!(Upiu::reject(&from_t, 1).b5, 0xf0, "REJECT of a UPIU from the target takes byte 5");
    let rj = Upiu::reject(&cmd, 1);
    assert_eq!((rj.b6, rj.tsf[0]), (1, 1), "Table 10.58: Response 01h, Basic Header Status");
}

#[test]
fn flag_bits_of_the_header() {
    for f in 0..=255u8 {
        let mut u = Upiu::new(0x21, 0, 0);
        u.flags = f;
        assert_eq!((u.flag_r(), u.flag_w(), u.flag_o(), u.flag_u(), u.flag_d(), u.flag_t()), (f & 0x40 != 0, f & 0x20 != 0, f & 0x40 != 0, f & 0x20 != 0, f & 0x10 != 0, f & 0x08 != 0), "flags {f:02x}");
    }
    let c = Upiu::command(1, 2, true, false, 0, &[0]);
    assert_eq!((c.flags, c.lun), (0x40, 2));
    assert_eq!(Upiu::command(1, 2, false, true, 0, &[0]).flags, 0x20);
    let r = Upiu::response(&c, 0, true, false, 0, None);
    assert_eq!(r.flags, 0x40, "Flags.O");
    assert_eq!(Upiu::response(&c, 0, false, true, 0, None).flags, 0x20, "Flags.U");
}

#[test]
fn cdb_is_at_most_16_bytes_and_parameters_have_their_own_words() {
    let long = [0xaau8; 20];
    let u = Upiu::command(1, 0, false, false, 0, &long);
    assert_eq!(&u.tsf[4..20], &[0xaa; 16], "16 bytes of CDB");
    let short = Upiu::command(1, 0, false, false, 0, &[1, 2, 3]);
    assert_eq!(&short.tsf[4..9], &[1, 2, 3, 0, 0]);
    let t = Upiu::tm_req(1, 0, 1, 0x0102_0304, 0x0506_0708, 0x090a_0b0c);
    assert_eq!((t.tm_p(0), t.tm_p(1), t.tm_p(2)), (0x0102_0304, 0x0506_0708, 0x090a_0b0c));
    // sense data: Sense Data Length (2 bytes) then the data
    for (n, want) in [(0usize, false), (1, false), (2, true), (3, true)] {
        let mut r = Upiu::new(0x21, 0, 0);
        r.data = vec![0, 1, 9][..n.min(3)].to_vec();
        r.data.resize(n, 0);
        if n >= 2 {
            r.data[1] = 1;
        }
        assert_eq!(r.sense().is_some(), want, "{n} data bytes");
    }
    let mut r = Upiu::new(0x21, 0, 0);
    r.data = vec![0, 4, 0xa, 0xb, 0xc, 0xd, 0xe];
    assert_eq!(r.sense().map(|(l, d)| (l, d.to_vec())), Some((4, vec![0xa, 0xb, 0xc, 0xd])), "Sense Data Length bytes, data limited by it");
}

#[test]
fn link_words_are_little_endian() {
    assert_eq!(to_words(&[1, 2, 3, 4, 5, 6, 7, 8]), vec![0x0403_0201, 0x0807_0605]);
    assert_eq!(from_words(&[0x0403_0201, 0x0807_0605]), vec![1, 2, 3, 4, 5, 6, 7, 8]);
}

#[test]
fn host_memory_is_sparse_and_zero_filled() {
    let mut m = Mem::new();
    assert_eq!(m.vec(0x1234_5678, 9), vec![0; 9], "unwritten bytes read as zero");
    assert_eq!(m.r32(0xffff_fffc), 0);
    m.w32(0x1000_0ffe, 0x0403_0201); // crosses a 4 KB boundary
    assert_eq!(m.vec(0x1000_0ffe, 4), vec![1, 2, 3, 4]);
    assert_eq!(m.vec(0x1000_0ffc, 8), vec![0, 0, 1, 2, 3, 4, 0, 0], "the bytes around a write stay zero, in both pages");
    m.write(0x2000_0000, &[7]);
    assert_eq!(m.vec(0x2000_0000, 3), vec![7, 0, 0]);
    assert_eq!(m.vec(0x1fff_ffff, 2), vec![0, 7]);
    let m2 = m.clone();
    assert_eq!(m2.r32(0x1000_0ffe), 0x0403_0201);
}

#[test]
fn sha256_and_hmac_at_the_sizes_where_padding_and_key_handling_change() {
    let sha = [
        (0usize, "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"),
        (1, "e77b9a9ae9e30b0dbdb6f510a264ef9de781501d7b6b92ae89eb059c5ab743db"),
        (55, "569ba4c20ea065a75dd3b7fb90576bdac569fb89fbff8cc87816c95fd6dee19e"),
        (56, "514aeb05369e90e3a13b5b43538ccb7d13d98ee0c940553f93e5efdd11f66d43"),
        (57, "69ebd20ae323fdec2cce2cfa044cd44f1c4b5500fbef7816f71e3fac275cb327"),
        (63, "93208ea0e41a780133d7b635293a94fa7678323e58edc0d52fc3f42123c210f0"),
        (64, "56c7bd716afe07bd031383060f00587dfa7550390a3b5a9e4cb391067aaa02fc"),
        (65, "52d44b490e844f981d3d16c2cf0592d1aebe6ffcea0ee55c85615ca27bbf44c9"),
        (119, "c005b7b6511226b5945ff09cd46fac2666e40a6513dccc146517678254cc1d35"),
        (120, "4365101a717d6b963f38a2a875d2c6c24dcd88462d1deb6f72048d0dc54ea354"),
        (128, "af02a3493a56a61969db16565113058d31c1a34ff14bd0288b001c130a3aea59"),
    ];
    for (n, want) in sha {
        let m: Vec<u8> = (0..n).map(|i| (i * 3 + 5) as u8).collect();
        assert_eq!(hex(&sha256(&m)), want, "SHA-256 of {n} bytes (Python hashlib)");
    }
    let msg: Vec<u8> = b"msg-".iter().copied().chain(0..101u8).collect();
    let mac = [
        (1usize, "80ef5ad3455c5df2960d438017ba0411492326ef3c0147a1f5272ca424252f25"),
        (31, "7dad276e5325b5ea376f87fbbc443811096c8744d1ef0603ed25f58a9d786426"),
        (32, "e7f76d1ad4797ff8294b61b7796e2fe8a3fb3c49882c168bb7cb68d5f3deb28d"),
        (63, "528efb63c4155aa91146008ba8ff9c40b30998eea906e18beacbd4b2e6c35119"),
        (64, "601f7d5b70cb1f201449e5a0f532834cc50a1870960e2651ff9ec4c5aad4908e"),
        (65, "ca5846e38ad9dabe1856956bc4d423945c4c2b74118aa0dff9f38e8580a2fa0c"),
        (66, "f0ac1c5f4a7a45494a7fd41d908dd1d3f19c212c289c6e2bd41bccaf506247a1"),
        (131, "7c43484a88caf91585a39c74899977b9c180a6f8687c8eb3ba6790c6d310b27f"),
    ];
    for (n, want) in mac {
        let key: Vec<u8> = (0..n).map(|i| (i * 7 + 1) as u8).collect();
        assert_eq!(hex(&hmac_sha256(&key, &msg)), want, "HMAC SHA-256 with a key of {n} bytes (Python hmac)");
    }
}

#[test]
fn padding_and_extra_header_segments_on_the_wire() {
    // 10.6.1: the data segment is padded to a multiple of 4 bytes with zeros; Total EHS Length counts 32 byte units between the header and the data
    let u = Upiu::data_out(3, 0, 0, &[1, 2, 3, 4, 5]);
    let b = u.to_bytes();
    assert_eq!(b.len(), 32 + 8);
    assert_eq!(&b[32..], &[1, 2, 3, 4, 5, 0, 0, 0]);
    let mut e = Upiu::command(1, 0, false, false, 0, &[0]);
    e.ehs_len = 2;
    e.ehs = (0..64u8).collect();
    e.dsl = 3;
    e.data = vec![9, 8, 7];
    let b = e.to_bytes();
    assert_eq!(b.len(), 32 + 64 + 4);
    let p = Upiu::parse(&b).unwrap();
    assert_eq!((p.ehs.clone(), p.data.clone()), ((0..64u8).collect::<Vec<_>>(), vec![9, 8, 7]));
    assert!(p.len_ok(b.len()));
    assert!(!p.len_ok(b.len() + 4) && !p.len_ok(b.len() - 4) && !p.len_ok(b.len() + 1));
    // truncated input: what fits is returned
    let t = Upiu::parse(&b[..32 + 40]).unwrap();
    assert_eq!(t.ehs.len(), 40);
}
