// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Small text helpers shared by the filters that inspect the source around a diagnostic.

/// `src` with every comment and string literal body replaced by spaces, newlines kept, so byte
/// offsets and line numbers still match the original.
pub fn mask_comments(src: &str) -> String {
    let b = src.as_bytes();
    let mut out = b.to_vec();
    let mut i = 0;
    while i < b.len() {
        match (b[i], b.get(i + 1).copied()) {
            (b'/', Some(b'/')) => {
                while i < b.len() && b[i] != b'\n' {
                    out[i] = b' ';
                    i += 1;
                }
            }
            (b'/', Some(b'*')) => {
                out[i] = b' ';
                out[i + 1] = b' ';
                i += 2;
                while i < b.len() && !(b[i] == b'*' && b.get(i + 1) == Some(&b'/')) {
                    if b[i] != b'\n' {
                        out[i] = b' ';
                    }
                    i += 1;
                }
                if i < b.len() {
                    out[i] = b' ';
                    out[i + 1] = b' ';
                    i += 2;
                }
            }
            (b'"', _) => {
                i += 1;
                while i < b.len() && b[i] != b'"' && b[i] != b'\n' {
                    if b[i] == b'\\' && i + 1 < b.len() {
                        out[i] = b' ';
                        i += 1;
                    }
                    out[i] = b' ';
                    i += 1;
                }
                i += 1;
            }
            _ => i += 1,
        }
    }
    String::from_utf8(out).unwrap_or_else(|_| src.to_string())
}

pub fn is_ident_byte(c: u8) -> bool {
    c.is_ascii_alphanumeric() || c == b'_' || c == b'$'
}

/// The identifier that starts at `s` (after leading whitespace), and the rest.
pub fn take_ident(s: &str) -> Option<(&str, &str)> {
    let s = s.trim_start();
    let n = s.bytes().take_while(|&c| is_ident_byte(c)).count();
    (n > 0).then(|| (&s[..n], &s[n..]))
}

/// Index just past the bracket group opened at `s[open]`, nesting `(`/`[`/`{`.
pub fn matching_close(s: &str, open: usize) -> Option<usize> {
    let b = s.as_bytes();
    let mut depth = 0usize;
    for (i, &c) in b.iter().enumerate().skip(open) {
        match c {
            b'(' | b'[' | b'{' => depth += 1,
            b')' | b']' | b'}' => {
                depth = depth.checked_sub(1)?;
                if depth == 0 {
                    return Some(i + 1);
                }
            }
            _ => {}
        }
    }
    None
}

/// Split `s` at commas that are not nested in brackets.
pub fn split_top_commas(s: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let mut depth = 0i32;
    let mut start = 0;
    for (i, c) in s.bytes().enumerate() {
        match c {
            b'(' | b'[' | b'{' => depth += 1,
            b')' | b']' | b'}' => depth -= 1,
            b',' if depth == 0 => {
                out.push(&s[start..i]);
                start = i + 1;
            }
            _ => {}
        }
    }
    out.push(&s[start..]);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn masks_comments_and_strings_keeping_length() {
        let s = "a // x\nb /* y\n z */ c \"q//r\" d";
        let m = mask_comments(s);
        assert_eq!(m.len(), s.len());
        assert_eq!(m.matches('\n').count(), 2);
        assert!(!m.contains('x') && !m.contains('y') && !m.contains('q'));
        assert!(m.contains('a') && m.contains('d'));
    }

    #[test]
    fn splits_only_top_level_commas() {
        assert_eq!(
            split_top_commas("a, b[1,2], {c,d}"),
            ["a", " b[1,2]", " {c,d}"]
        );
    }
}
