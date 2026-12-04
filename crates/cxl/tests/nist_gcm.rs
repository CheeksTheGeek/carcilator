// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The from-scratch AES-256-GCM (`aesgcm`) against the NIST CAVP GCM vectors (`tests/nist/*.rsp`, unchanged public files): every encryption vector (ciphertext and tag, all IV lengths 8 / 96 / 1024 bits,
//! all tag lengths 32..128, all plaintext / AAD lengths) and every decryption vector including the authentication-failure cases (a tag mismatch must be detected, a valid tag must reproduce the plaintext).

use cxl::aesgcm::Gcm;

fn hex(s: &str) -> Vec<u8> {
    (0..s.len() / 2).map(|i| u8::from_str_radix(&s[2 * i..2 * i + 2], 16).unwrap()).collect()
}

#[derive(Default, Clone)]
struct Vec1 {
    key: Vec<u8>,
    iv: Vec<u8>,
    pt: Option<Vec<u8>>,
    ct: Vec<u8>,
    aad: Vec<u8>,
    tag: Vec<u8>,
    fail: bool,
    taglen: usize,
}

fn parse(text: &str) -> Vec<Vec1> {
    let mut out = vec![];
    let mut cur: Option<Vec1> = None;
    let mut taglen = 0usize;
    for l in text.lines() {
        let l = l.trim();
        if let Some(r) = l.strip_prefix("[Taglen = ") {
            taglen = r.trim_end_matches(']').parse().unwrap();
        } else if l.starts_with("Count") {
            if let Some(c) = cur.take() {
                out.push(c);
            }
            cur = Some(Vec1 { taglen, ..Default::default() });
        } else if let Some(c) = cur.as_mut() {
            if l == "FAIL" {
                c.fail = true;
            } else if let Some((k, v)) = l.split_once(" = ") {
                match k {
                    "Key" => c.key = hex(v),
                    "IV" => c.iv = hex(v),
                    "PT" => c.pt = Some(hex(v)),
                    "CT" => c.ct = hex(v),
                    "AAD" => c.aad = hex(v),
                    "Tag" => c.tag = hex(v),
                    _ => {}
                }
            } else if let Some(k) = l.strip_suffix(" =") {
                // an empty value
                match k {
                    "PT" => c.pt = Some(vec![]),
                    "CT" => c.ct = vec![],
                    "AAD" => c.aad = vec![],
                    _ => {}
                }
            }
        }
    }
    out.extend(cur);
    out
}

fn run(v: &Vec1, data: &[u8], enc: bool) -> (Vec<u8>, Vec<u8>) {
    let key: [u8; 32] = v.key.clone().try_into().unwrap();
    let mut g = Gcm::new_iv(&key, &v.iv);
    // the AAD and the data go in odd pieces: the incremental interface must not matter
    let cut = v.aad.len() / 3;
    g.aad(&v.aad[..cut]);
    g.aad(&v.aad[cut..]);
    let mut d = data.to_vec();
    let c = d.len() / 3;
    let (a, b) = d.split_at_mut(c);
    g.crypt(a, enc);
    g.crypt(b, enc);
    let tag = g.tag()[..v.taglen / 8].to_vec();
    (d, tag)
}

#[test]
fn cavp_gcm_encrypt_256() {
    let vs = parse(include_str!("nist/gcmEncryptExtIV256.rsp"));
    assert_eq!(vs.len(), 7875);
    for (i, v) in vs.iter().enumerate() {
        let (ct, tag) = run(v, v.pt.as_ref().unwrap(), true);
        assert_eq!(ct, v.ct, "encrypt vector {i}: ciphertext");
        assert_eq!(tag, v.tag, "encrypt vector {i}: tag");
    }
}

#[test]
fn cavp_gcm_decrypt_256() {
    let vs = parse(include_str!("nist/gcmDecrypt256.rsp"));
    assert_eq!(vs.len(), 7875);
    let (mut fails, mut passes) = (0, 0);
    for (i, v) in vs.iter().enumerate() {
        let (pt, tag) = run(v, &v.ct, false);
        let ok = tag == v.tag;
        assert_eq!(ok, !v.fail, "decrypt vector {i}: authentication verdict");
        if ok {
            assert_eq!(&pt, v.pt.as_ref().unwrap(), "decrypt vector {i}: plaintext");
            passes += 1;
        } else {
            fails += 1;
        }
    }
    assert_eq!(fails, 3919);
    assert_eq!(passes, 7875 - 3919);
}
