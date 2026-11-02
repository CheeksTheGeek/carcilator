//! Port of verilated_vcd_c.cpp / verilated_vcd_c.h (Verilator 5.053 rev 1838b6ed0)
//!
//! Byte-identical VCD writer.  The write buffer model (chunk size, flush threshold,
//! time-stamp back-up) is reproduced because flush points decide whether a repeated
//! `#t` line collapses (verilated_vcd_c.cpp:191).  File rollover (`rolloverSize`,
//! [`VcdWriter::with_rollover`]) follows `openNextImp` / `preChangeDump`.  Not ported: the
//! parallel trace buffers and the SystemC wrapper.

use std::collections::HashMap;
use std::io::{self, Write};

use crate::cfmt::fmt_g;
use crate::prefix::PrefixStack;
use crate::tracer::{Backend, TraceConfig, timescaled_str};
use crate::types::{Form, PrefixType, SigDecl, last_word};

/// Creates the next numbered file by name.
type OpenNext<W> = Box<dyn FnMut(&str) -> io::Result<W>>;

/// How `VerilatedVcd` rolls over into numbered files: the header goes to `<name>_cat0000`, the
/// dump continues in `_cat0001` and moves on to the next whenever more than `size` bytes of
/// the current one have been flushed.
struct Rollover<W> {
    size: u64,
    filename: String,
    open: OpenNext<W>,
    /// `m_wroteBytes`: bytes flushed to the current file.
    wrote: u64,
}

/// `openNextImp`'s file name: `<stem>_cat0000.<ext>`, or the next number of an existing one.
pub fn next_cat_name(filename: &str) -> String {
    let mut name = filename.as_bytes().to_vec();
    let Some(pos) = filename.rfind('.') else {
        return format!("{filename}_cat0000");
    };
    let is_cat = pos > 8
        && &name[pos - 8..pos - 4] == b"_cat"
        && name[pos - 4..pos].iter().all(u8::is_ascii_digit);
    if is_cat {
        for i in (pos - 4..pos).rev() {
            name[i] += 1;
            if name[i] <= b'9' {
                break;
            }
            name[i] = b'0';
        }
        String::from_utf8_lossy(&name).into_owned()
    } else {
        format!("{}_cat0000{}", &filename[..pos], &filename[pos..])
    }
}

pub struct VcdWriter<W: Write> {
    out: W,
    rollover: Option<Rollover<W>>,
    err: Option<io::Error>,
    buf: Vec<u8>,
    chunk: usize,
    time_begin: Option<usize>,
    time_end: Option<usize>,
    indent: i32,
    prefixes: PrefixStack,
    suffixes: HashMap<u32, Vec<u8>>,
    max_signal_bytes: usize,
}

fn proper_scope(ty: PrefixType) -> bool {
    matches!(
        ty,
        PrefixType::ScopeModule
            | PrefixType::ScopeInterface
            | PrefixType::StructPacked
            | PrefixType::StructUnpacked
            | PrefixType::UnionPacked
    )
}

impl<W: Write> VcdWriter<W> {
    pub fn new(out: W) -> Self {
        VcdWriter {
            out,
            rollover: None,
            err: None,
            buf: Vec::new(),
            chunk: 8 * 1024,
            time_begin: None,
            time_end: None,
            indent: 0,
            prefixes: PrefixStack::default(),
            suffixes: HashMap::new(),
            max_signal_bytes: 0,
        }
    }

    /// Roll over into numbered files (`rolloverSize(size)` before `open(filename)`). `first` is
    /// the already opened header file `next_cat_name(filename)`; `open` creates each later one
    /// by name. The first data file is `next_cat_name` of the header's.
    pub fn with_rollover(
        mut self,
        size: u64,
        filename: String,
        open: impl FnMut(&str) -> io::Result<W> + 'static,
    ) -> Self {
        self.rollover = Some(Rollover {
            size,
            filename,
            open: Box::new(open),
            wrote: 0,
        });
        self
    }

    /// `openNextImp(true)`: close the current file and continue in the next one.
    fn open_next(&mut self) {
        self.flush_all();
        let Some(r) = self.rollover.as_mut() else {
            return;
        };
        r.filename = next_cat_name(&r.filename);
        match (r.open)(&r.filename) {
            Ok(w) => {
                self.out = w;
                r.wrote = 0;
            }
            Err(e) => self.err = Some(e),
        }
    }

    /// `closePrev`: flush the buffer and the file.
    fn flush_all(&mut self) {
        self.buffer_flush();
        if self.err.is_none()
            && let Err(e) = self.out.flush()
        {
            self.err = Some(e);
        }
    }

    pub fn into_inner(self) -> W {
        self.out
    }

    /// `m_wrFlushp` as an offset into the buffer.
    fn flush_at(&self) -> usize {
        self.chunk * 6
    }

    fn buffer_check(&mut self) {
        if self.buf.len() > self.flush_at() {
            self.buffer_flush();
        }
    }

    /// `bufferFlush` (verilated_vcd_c.cpp:280)
    fn buffer_flush(&mut self) {
        if self.err.is_none()
            && let Err(e) = self.out.write_all(&self.buf)
        {
            self.err = Some(e);
        }
        if let Some(r) = self.rollover.as_mut() {
            r.wrote += self.buf.len() as u64;
        }
        self.buf.clear();
        self.time_begin = None;
        self.time_end = None;
    }

    /// `bufferResize`: only the chunk size matters for flush points.
    fn buffer_resize(&mut self, minsize: usize) {
        if minsize > self.chunk {
            self.chunk = (minsize * 2).div_ceil(1024) * 1024;
        }
    }

    /// `printStr`: one `bufferCheck` per character.
    fn print_str(&mut self, s: &str) {
        for &b in s.as_bytes() {
            self.buf.push(b);
            self.buffer_check();
        }
    }

    fn print_indent(&mut self, level_change: i32) {
        if level_change < 0 {
            self.indent += level_change;
        }
        for _ in 0..self.indent {
            self.print_str(" ");
        }
        if level_change > 0 {
            self.indent += level_change;
        }
    }

    /// `finishLine`: append the code suffix, then flush if past the threshold.
    fn finish_line(&mut self, code: u32) {
        let suffix = self
            .suffixes
            .get(&code)
            .expect("VCD code was not declared enabled");
        self.buf.extend_from_slice(suffix);
        self.buffer_check();
    }

    fn emit_bits(&mut self, code: u32, v: u64, bits: u32) {
        self.buf.push(b'b');
        for i in (0..bits).rev() {
            self.buf.push(b'0' | ((v >> i) & 1) as u8);
        }
        self.finish_line(code);
    }
}

/// The VCD identifier of a code: bijective base 94 from '!' (verilated_vcd_c.cpp:403).
fn vcd_code(code: u32) -> String {
    let mut s = String::new();
    let mut c = code;
    loop {
        s.push((b'!' + (c % 94) as u8) as char);
        c /= 94;
        if c == 0 {
            break;
        }
        c -= 1;
    }
    s
}

impl<W: Write> Backend for VcdWriter<W> {
    fn open(&mut self, cfg: &TraceConfig) {
        self.print_str("$version Generated by VerilatedVcd $end\n");
        self.print_str("$timescale ");
        self.print_str(&timescaled_str(cfg.time_res));
        self.print_str(" $end\n");
        // Scope and signal definitions are printed one level deeper
        self.indent += 1;
    }

    fn end_decls(&mut self, _next_code: u32) {
        self.indent -= 1;
        self.print_str("$enddefinitions $end\n\n\n");
        // When using rollover, the first chunk contains the header only.
        if self.rollover.is_some() {
            self.open_next();
        }
    }

    fn pre_change_dump(&mut self) -> bool {
        let due = self
            .rollover
            .as_ref()
            .is_some_and(|r| r.size > 0 && r.wrote > r.size);
        if due {
            self.open_next();
        }
        due
    }

    fn prefix(&self) -> &str {
        self.prefixes.prefix()
    }

    fn push_prefix(&mut self, name: &str, ty: PrefixType, _left: i32, _right: i32) {
        let proper = proper_scope(ty);
        if let (Some(scope), true) = (self.prefixes.push(name, ty, proper), proper) {
            self.print_indent(1);
            self.print_str("$scope module ");
            self.print_str(&scope);
            self.print_str(" $end\n");
        }
    }

    fn pop_prefix(&mut self) {
        let ty = self.prefixes.pop();
        if proper_scope(ty) {
            self.print_indent(-1);
            self.print_str("$upscope $end\n");
        }
    }

    fn declare(&mut self, d: &SigDecl, hier: &str, enabled: bool) {
        let bits = d.bits() as usize;
        // Keep upper bound on bytes a single signal can emit into the buffer
        self.max_signal_bytes = self.max_signal_bytes.max(bits + 32);
        self.buffer_resize(self.max_signal_bytes + 1024);
        if !enabled {
            return;
        }
        let id = vcd_code(d.code);
        // 1 bit values don't have a ' ' separator between value and string code
        let mut suffix = Vec::new();
        if bits != 1 {
            suffix.push(b' ');
        }
        suffix.extend_from_slice(id.as_bytes());
        suffix.push(b'\n');
        self.suffixes.insert(d.code, suffix);

        let wirep = match (d.form, d.ty) {
            (Form::Event, _) => "event",
            (Form::Double, _) => "real",
            _ => "wire",
        };
        let mut decl = format!("$var {wirep} {bits} {id} {}", last_word(hier));
        if let Some(n) = d.array {
            decl.push_str(&format!("[{n}]"));
        }
        if d.form.is_bussed() {
            decl.push_str(&format!(" [{}:{}]", d.msb, d.lsb));
        }
        decl.push_str(" $end\n");
        self.print_indent(0);
        self.print_str(&decl);
    }

    fn emit_time_change(&mut self, t: u64) {
        // If the last output was a timestamp, back up and overwrite it.
        if let Some(begin) = self.time_begin
            && self.time_end == Some(self.buf.len())
        {
            self.buf.truncate(begin);
        }
        self.time_begin = Some(self.buf.len());
        self.print_str("#");
        self.print_str(&t.to_string());
        self.print_str("\n");
        self.time_end = Some(self.buf.len());
    }

    fn emit_event(&mut self, code: u32) {
        self.buf.push(b'1');
        self.finish_line(code);
    }

    fn emit_bit(&mut self, code: u32, v: u8) {
        self.buf.push(b'0' | v);
        self.finish_line(code);
    }

    fn emit_cdata(&mut self, code: u32, v: u8, bits: u32) {
        self.emit_bits(code, u64::from(v), bits);
    }

    fn emit_sdata(&mut self, code: u32, v: u16, bits: u32) {
        self.emit_bits(code, u64::from(v), bits);
    }

    fn emit_idata(&mut self, code: u32, v: u32, bits: u32) {
        self.emit_bits(code, u64::from(v), bits);
    }

    fn emit_qdata(&mut self, code: u32, v: u64, bits: u32) {
        self.emit_bits(code, v, bits);
    }

    fn emit_wdata(&mut self, code: u32, words: &[u32], bits: u32) {
        self.buf.push(b'b');
        // The most significant word holds bitsInMSW bits (verilated_vcd_c.cpp:676)
        let in_msw = if !bits.is_multiple_of(32) {
            bits % 32
        } else {
            32
        };
        for (n, w) in words.iter().enumerate().rev() {
            let nb = if n == words.len() - 1 { in_msw } else { 32 };
            for i in (0..nb).rev() {
                self.buf.push(b'0' | ((w >> i) & 1) as u8);
            }
        }
        self.finish_line(code);
    }

    fn emit_double(&mut self, code: u32, v: f64) {
        self.buf.push(b'r');
        self.buf.extend_from_slice(fmt_g(v, 16).as_bytes());
        self.finish_line(code);
    }

    fn flush(&mut self) {
        self.buffer_flush();
        if self.err.is_none()
            && let Err(e) = self.out.flush()
        {
            self.err = Some(e);
        }
    }

    fn close(&mut self) -> io::Result<()> {
        self.flush();
        match self.err.take() {
            Some(e) => Err(e),
            None => Ok(()),
        }
    }
}
