// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The Jam lexer: splits a program into statements (token lists ending at `;`). Comments (`'` to end of line) and `REM ... ;` statements
//! are dropped, `NOTE` and `CRC` statements are kept as single tokens (their text is not Jam syntax).

use crate::JamError;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Tok {
    /// An identifier or keyword, upper-cased (the language is not case sensitive). May end in `$` (`CHR$`).
    Ident(String),
    /// A decimal number made of digits only.
    Num(i64),
    /// A token that starts with a digit and contains letters: a hexadecimal Boolean array literal (`0FF`).
    HexLit(String),
    Str(String),
    /// The data of `BIN`, `HEX`, `RLC` and `ACA` array initialisation, case preserved, white space and comments removed.
    Raw(String),
    Sym(&'static str),
    /// `NOTE <key> <text>;`
    Note(String, String),
    /// `CRC <hex>;` with the byte offset of the `C`.
    Crc(String, usize),
}

#[derive(Clone, Debug)]
pub struct Stmt {
    pub toks: Vec<Tok>,
    /// 1-based line of the first token.
    pub line: usize,
}

const SYMS: [&str; 24] = [
    "==", "!=", "<=", ">=", "<<", ">>", "&&", "||", "..", ";", ",", ":", "(", ")", "[", "]", "=", "<", ">", "+", "-", "*", "/", "%",
];
const SYMS1: [&str; 6] = ["&", "|", "^", "~", "!", "$"];

fn sym(s: &str) -> Option<&'static str> {
    SYMS.iter().chain(SYMS1.iter()).find(|&&x| x == s).copied()
}

pub fn lex(src: &str) -> Result<Vec<Stmt>, (JamError, usize)> {
    let b = src.as_bytes();
    let mut i = 0;
    let mut line = 1;
    let mut stmts = Vec::new();
    let mut cur: Vec<Tok> = Vec::new();
    let mut cur_line = 1;
    // true while no token of the current statement has been read, or only a label
    let mut at_start = true;
    while i < b.len() {
        let c = b[i];
        if c == b'\n' {
            line += 1;
            i += 1;
            continue;
        }
        if c.is_ascii_whitespace() {
            i += 1;
            continue;
        }
        if c == b'\'' {
            while i < b.len() && b[i] != b'\n' {
                i += 1;
            }
            continue;
        }
        if cur.is_empty() {
            cur_line = line;
        }
        if c == b'"' {
            let s = i + 1;
            let mut j = s;
            while j < b.len() && b[j] != b'"' {
                if b[j] == b'\n' {
                    line += 1;
                }
                j += 1;
            }
            if j >= b.len() {
                return Err((JamError::Syntax, cur_line));
            }
            cur.push(Tok::Str(src[s..j].to_string()));
            i = j + 1;
            at_start = false;
            continue;
        }
        if c.is_ascii_alphabetic() {
            let s = i;
            while i < b.len() && (b[i].is_ascii_alphanumeric() || b[i] == b'_') {
                i += 1;
            }
            if i < b.len() && b[i] == b'$' {
                i += 1;
            }
            let w = src[s..i].to_ascii_uppercase();
            if at_start && cur.is_empty() && matches!(w.as_str(), "REM" | "NOTE" | "CRC") {
                match w.as_str() {
                    "REM" => {
                        i = skip_rem(b, i, &mut line)?;
                        continue;
                    }
                    "NOTE" => {
                        let (t, ni) = read_note(src, i, &mut line, cur_line)?;
                        stmts.push(Stmt { toks: vec![t], line: cur_line });
                        i = ni;
                        continue;
                    }
                    _ => {
                        let mut j = i;
                        while j < b.len() && b[j] != b';' {
                            j += 1;
                        }
                        let v = src[i..j].trim().to_ascii_uppercase();
                        stmts.push(Stmt { toks: vec![Tok::Crc(v, s)], line: cur_line });
                        i = (j + 1).min(b.len());
                        continue;
                    }
                }
            }
            let data_fmt = matches!(w.as_str(), "BIN" | "HEX" | "RLC" | "ACA") && matches!(cur.last(), Some(Tok::Sym("=")));
            cur.push(Tok::Ident(w));
            at_start = false;
            if data_fmt {
                let mut raw = String::new();
                while i < b.len() && b[i] != b';' {
                    match b[i] {
                        b'\n' => line += 1,
                        b'\'' => {
                            while i < b.len() && b[i] != b'\n' {
                                i += 1;
                            }
                            continue;
                        }
                        c if c.is_ascii_whitespace() => {}
                        c => raw.push(c as char),
                    }
                    i += 1;
                }
                cur.push(Tok::Raw(raw));
            }
            continue;
        }
        if c.is_ascii_digit() {
            let s = i;
            while i < b.len() && (b[i].is_ascii_alphanumeric() || b[i] == b'_') {
                i += 1;
            }
            let w = &src[s..i];
            if w.bytes().all(|x| x.is_ascii_digit()) && !(w.len() > 1 && w.starts_with('0')) {
                let n: i64 = w.parse().map_err(|_| (JamError::Syntax, cur_line))?;
                cur.push(Tok::Num(n));
            } else {
                cur.push(Tok::HexLit(w.to_ascii_uppercase()));
            }
            at_start = false;
            continue;
        }
        let two = src.get(i..i + 2).and_then(sym);
        let one = src.get(i..i + 1).and_then(sym);
        let Some(s) = two.or(one) else { return Err((JamError::Syntax, cur_line)) };
        i += s.len();
        if s == ";" {
            if !cur.is_empty() {
                stmts.push(Stmt { toks: std::mem::take(&mut cur), line: cur_line });
            }
            at_start = true;
        } else {
            // a label (`name:`) leaves the next token at the start of a statement
            at_start = s == ":" && cur.len() == 1;
            cur.push(Tok::Sym(s));
        }
    }
    if !cur.is_empty() {
        // a statement without its terminating semicolon at the end of the file
        return Err((JamError::Syntax, cur_line));
    }
    Ok(stmts)
}

/// `REM` ... `;` with comments and quoted strings recognised inside (the `;` must not hide in either).
fn skip_rem(b: &[u8], mut i: usize, line: &mut usize) -> Result<usize, (JamError, usize)> {
    let l0 = *line;
    while i < b.len() {
        match b[i] {
            b'\n' => *line += 1,
            b'\'' => {
                while i < b.len() && b[i] != b'\n' {
                    i += 1;
                }
                continue;
            }
            b'"' => {
                i += 1;
                while i < b.len() && b[i] != b'"' {
                    if b[i] == b'\n' {
                        *line += 1;
                    }
                    i += 1;
                }
            }
            b';' => return Ok(i + 1),
            _ => {}
        }
        i += 1;
    }
    Err((JamError::Syntax, l0))
}

/// `NOTE <key> <text>;`: the key is an identifier or a quoted string, the text runs to `;` (a quoted text may contain `;`, `:` and `'`).
fn read_note(src: &str, mut i: usize, line: &mut usize, l0: usize) -> Result<(Tok, usize), (JamError, usize)> {
    let b = src.as_bytes();
    let skip_ws = |i: &mut usize, line: &mut usize| {
        while *i < b.len() && b[*i].is_ascii_whitespace() {
            if b[*i] == b'\n' {
                *line += 1;
            }
            *i += 1;
        }
    };
    skip_ws(&mut i, line);
    let key = if i < b.len() && b[i] == b'"' {
        let s = i + 1;
        let j = src[s..].find('"').ok_or((JamError::Syntax, l0))? + s;
        i = j + 1;
        src[s..j].to_string()
    } else {
        let s = i;
        while i < b.len() && (b[i].is_ascii_alphanumeric() || b[i] == b'_') {
            i += 1;
        }
        src[s..i].to_string()
    };
    if key.is_empty() || key.len() > 32 || !key.as_bytes()[0].is_ascii_alphabetic() {
        return Err((JamError::Syntax, l0));
    }
    skip_ws(&mut i, line);
    let val = if i < b.len() && b[i] == b'"' {
        let s = i + 1;
        let j = src[s..].find('"').ok_or((JamError::Syntax, l0))? + s;
        i = j + 1;
        skip_ws(&mut i, line);
        if i >= b.len() || b[i] != b';' {
            return Err((JamError::Syntax, l0));
        }
        src[s..j].to_string()
    } else {
        let s = i;
        while i < b.len() && b[i] != b';' {
            if b[i] == b'\n' {
                *line += 1;
            }
            i += 1;
        }
        if i >= b.len() {
            return Err((JamError::Syntax, l0));
        }
        src[s..i].trim().to_string()
    };
    Ok((Tok::Note(key.to_ascii_uppercase(), val), i + 1))
}
