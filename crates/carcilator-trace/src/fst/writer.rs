//! Port of include/fstcpp/fstcpp_writer.{h,cpp}, fstcpp_variable_info.{h,cpp},
//! fstcpp_stream_write_helper.h and fstcpp.h (Verilator 5.053 rev 1838b6ed0)
//!
//! The libfstwriter FST encoder.  Value-change records are kept per variable as
//! structured records instead of the C++ packed byte vector; the emitted block
//! bytes are produced by the same encodings.  Compressed payloads come from
//! `lz4_flex` and `flate2` rather than liblz4/zlib, so compressed bytes (and the
//! "is compressing smaller" decisions) can differ from the C++ output while
//! decoding to the same data.
//!
//! Differences from the C++ writer:
//! * the 330-byte header area is written as zeros at `open` instead of being skipped
//!   with `seekp`, which only differs for a file that never receives a time step;
//! * the `emitValueChange(Handle, const char*)` entry point and blackout data are
//!   not ported (Verilator never calls them).

use std::io::{self, Seek, SeekFrom, Write};

use flate2::Compression;
use flate2::write::ZlibEncoder;

// ---- fstcpp.h -----------------------------------------------------------------------

pub type Handle = u32;
pub type EnumHandle = u32;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WriterPackType {
    Lz4,
    NoCompression,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum ScopeType {
    VcdModule = 0,
    VcdStruct = 6,
    VcdUnion = 7,
    VcdInterface = 9,
    SvArray = 22,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum VarType {
    VcdEvent = 0,
    VcdInteger = 1,
    VcdParameter = 2,
    VcdReal = 3,
    VcdRealParameter = 4,
    VcdSupply0 = 6,
    VcdSupply1 = 7,
    VcdTime = 8,
    VcdTri = 9,
    VcdTriand = 10,
    VcdTrior = 11,
    VcdTrireg = 12,
    VcdTri0 = 13,
    VcdTri1 = 14,
    VcdWire = 16,
    VcdRealtime = 20,
    GenString = 21,
    SvBit = 22,
    SvLogic = 23,
    SvInt = 24,
    SvShortint = 25,
    SvLongint = 26,
    SvByte = 27,
    SvShortreal = 29,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum VarDirection {
    Implicit = 0,
    Input = 1,
    Output = 2,
    Inout = 3,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum AttrType {
    Misc = 0,
    Array = 1,
    Enum = 2,
    Pack = 3,
}

/// Attribute subtypes; the value ranges depend on the [`AttrType`].
pub mod attr_sub {
    pub const MISC_ENUMTABLE: u8 = 7;
    pub const ARRAY_UNPACKED: u8 = 1;
    pub const ARRAY_PACKED: u8 = 2;
    pub const PACK_UNPACKED: u8 = 1;
    pub const PACK_PACKED: u8 = 2;
}

const ATTR_BEGIN: u8 = 252;
#[allow(dead_code)]
const ATTR_END: u8 = 253;
const VCD_SCOPE: u8 = 254;
const VCD_UPSCOPE: u8 = 255;

const BLOCK_HEADER: u8 = 0;
const BLOCK_GEOMETRY: u8 = 3;
const BLOCK_HIER_LZ4: u8 = 6;
const BLOCK_WAVE_V3: u8 = 8;

const HEADER_SIZE: usize = 321;
const SHARED_BLOCK_HEADER_SIZE: usize = 9;
const MAX_BITWIDTH: u32 = 0x7f_ffff;
const ENDIANNESS_MAGIC: f64 = std::f64::consts::E;

/// `kEncodedBitToCharTable` (fstcpp.h:79)
const ENCODED_BIT_TO_CHAR: &[u8; 10] = b"01zxhuwl-?";

// ---- stream helpers (fstcpp_stream_write_helper.h) ---------------------------------

/// `writeLEB128`
pub(crate) fn put_leb128(buf: &mut Vec<u8>, mut v: u64) {
    loop {
        let nxt = v >> 7;
        if nxt == 0 {
            buf.push(v as u8);
            return;
        }
        buf.push((v as u8) | 0x80);
        v = nxt;
    }
}

/// `writeLEB128Signed`
pub(crate) fn put_leb128_signed(buf: &mut Vec<u8>, mut v: i64) {
    loop {
        let mut byt = (v as u8) | 0x80;
        v >>= 7;
        let more = !((v == 0 && byt & 0x40 == 0) || (v == -1 && byt & 0x40 != 0));
        if !more {
            byt &= 0x7f;
        }
        buf.push(byt);
        if !more {
            return;
        }
    }
}

/// `writeUIntPartialForValueChange` on a bit string: the top `ceil(bw/8)` bytes of the
/// value left-aligned in its word.  `bit(i)` returns bit i of the value.
fn put_msb_aligned(buf: &mut Vec<u8>, bw: u32, bit: impl Fn(u32) -> bool) {
    let nbytes = (bw as usize).div_ceil(8);
    let start = buf.len();
    buf.resize(start + nbytes, 0);
    for k in 0..bw {
        // k-th bit from the MSB
        if bit(bw - 1 - k) {
            buf[start + (k as usize) / 8] |= 0x80 >> (k % 8);
        }
    }
}

// ---- Header ----------------------------------------------------------------------

struct Header {
    start_time: u64,
    end_time: u64,
    timezero: i64,
    writer_memory_use: u64,
    num_scopes: u64,
    num_vars: u64,
    num_handles: u64,
    num_value_change_data_blocks: u64,
    writer: [u8; 128],
    date: [u8; 26],
    timescale: i8,
}

impl Default for Header {
    fn default() -> Self {
        Header {
            start_time: u64::MAX,
            end_time: 0,
            timezero: 0,
            writer_memory_use: 1 << 27,
            num_scopes: 0,
            num_vars: 0,
            num_handles: 0,
            num_value_change_data_blocks: 0,
            writer: [0; 128],
            date: [0; 26],
            timescale: -9,
        }
    }
}

// ---- VariableInfo (fstcpp_variable_info.h) ----------------------------------------

#[derive(Clone, Debug)]
enum Val {
    /// The initial record of an integer variable: VERILOG encoded with a=0, b=all ones.
    InitZ,
    /// A scalar value (ScalarInt<u8> for width <= 8, else ScalarInt<u64>).
    Bin(u64),
    /// LongInt, little-endian 64-bit words.
    Long(Vec<u64>),
    /// Double bit pattern.
    Dbl(u64),
}

#[derive(Clone, Debug)]
struct Rec {
    time_index: u64,
    val: Val,
}

struct VarInfo {
    bitwidth: u32,
    is_real: bool,
    recs: Vec<Rec>,
}

impl VarInfo {
    fn new(bitwidth: u32, is_real: bool) -> VarInfo {
        let init = if is_real {
            Val::Dbl(f64::NAN.to_bits())
        } else {
            Val::InitZ
        };
        VarInfo {
            bitwidth,
            is_real,
            recs: vec![Rec {
                time_index: 0,
                val: init,
            }],
        }
    }

    fn num_words64(&self) -> usize {
        (self.bitwidth as usize).div_ceil(64)
    }

    fn is_long(&self) -> bool {
        !self.is_real && self.bitwidth > 64
    }

    fn scalar_bytes(&self) -> u32 {
        if self.bitwidth <= 8 { 1 } else { 8 }
    }

    /// Bytes the C++ packed vector spends on one record of this variable.
    fn rec_bytes(&self, val: &Val) -> u32 {
        let payload = match val {
            Val::Dbl(_) => 8,
            Val::Bin(_) => self.scalar_bytes(),
            Val::Long(w) => 8 * w.len() as u32,
            // VERILOG encoding: two values
            Val::InitZ => {
                if self.is_long() {
                    8 * self.bitwidth.div_ceil(32)
                } else {
                    2 * self.scalar_bytes()
                }
            }
        };
        9 + payload
    }

    fn push(&mut self, time_index: u64, val: Val) -> u32 {
        if time_index == u64::MAX {
            // This is the first value change, remove everything
            self.recs.clear();
        }
        let n = self.rec_bytes(&val);
        self.recs.push(Rec { time_index, val });
        n
    }

    /// `emitValueChange(time_index, uint64_t)`
    fn emit_u64(&mut self, time_index: u64, v: u64) -> u32 {
        let val = if self.is_real {
            Val::Dbl(v)
        } else if self.is_long() {
            let mut w = vec![0u64; self.num_words64()];
            w[0] = v;
            Val::Long(w)
        } else if self.bitwidth <= 8 {
            Val::Bin(u64::from(v as u8))
        } else {
            Val::Bin(v)
        };
        self.push(time_index, val)
    }

    /// `emitValueChange(time_index, const uint32_t*, BINARY)`
    fn emit_words32(&mut self, time_index: u64, v: &[u32]) -> u32 {
        assert!(
            !self.is_real,
            "emitValueChange(uint32_t*) not supported for Double"
        );
        let val = if self.is_long() {
            let nw32 = (self.bitwidth as usize).div_ceil(32);
            let mut w = Vec::with_capacity(self.num_words64());
            for j in 0..nw32 / 2 {
                w.push(u64::from(v[2 * j + 1]) << 32 | u64::from(v[2 * j]));
            }
            if !nw32.is_multiple_of(2) {
                w.push(u64::from(v[nw32 - 1]));
            }
            Val::Long(w)
        } else if self.bitwidth <= 8 {
            Val::Bin(u64::from(v[0] as u8))
        } else {
            Val::Bin(u64::from(v[1.min(v.len() - 1)]) << 32 | u64::from(v[0]))
        };
        self.push(time_index, val)
    }

    /// `keepOnlyTheLatestValue`
    fn keep_only_the_latest_value(&mut self) {
        let last = self.recs.pop().expect("a variable always has a record");
        self.recs.clear();
        self.recs.push(last);
    }

    /// `dumpInitialBits`
    fn dump_initial_bits(&self, buf: &mut Vec<u8>) {
        let bw = self.bitwidth;
        match &self.recs[0].val {
            Val::Dbl(b) => buf.extend_from_slice(&b.to_ne_bytes()),
            Val::InitZ => {
                // v0 = 0, v1 = ~0  ->  table[(1 << 1) | 0]
                buf.extend(std::iter::repeat_n(ENCODED_BIT_TO_CHAR[2], bw as usize));
            }
            Val::Bin(v) => {
                for i in (0..bw).rev() {
                    buf.push(if (v >> i) & 1 != 0 { b'1' } else { b'0' });
                }
            }
            Val::Long(w) => {
                for i in (0..bw).rev() {
                    let word = w[(i / 64) as usize];
                    buf.push(if (word >> (i % 64)) & 1 != 0 {
                        b'1'
                    } else {
                        b'0'
                    });
                }
            }
        }
    }

    /// `dumpValueChanges`: the per-variable change stream (all records but the first).
    fn dump_value_changes(&self) -> Vec<u8> {
        let mut buf = Vec::new();
        let bw = self.bitwidth;
        let mut prev_time_index = 0u64;
        for rec in self.recs.iter().skip(1) {
            let delta = rec.time_index.wrapping_sub(prev_time_index);
            prev_time_index = rec.time_index;
            match &rec.val {
                Val::Dbl(b) => {
                    // Double shall be treated as non-binary
                    put_leb128(&mut buf, (delta << 1) | 1);
                    buf.extend_from_slice(&b.to_ne_bytes());
                }
                Val::Bin(v) if bw == 1 => {
                    // fstcpp_variable_info.h:331; values above 1 (never produced by a masked
                    // 1-bit signal) select the non-binary codes, those above 9 stay unshifted
                    let code = match *v {
                        0 => delta << 2,
                        1 => (delta << 2) | (1 << 1),
                        2..=9 => {
                            // z, x, h, u, w, l, -, ?
                            const NB: [u64; 8] = [1, 0, 2, 3, 4, 5, 6, 7];
                            (delta << 4) | (NB[(*v - 2) as usize] << 1) | 1
                        }
                        _ => delta,
                    };
                    put_leb128(&mut buf, code);
                }
                Val::Bin(v) => {
                    put_leb128(&mut buf, delta << 1);
                    put_msb_aligned(&mut buf, bw, |i| (v >> i) & 1 != 0);
                }
                Val::Long(w) => {
                    put_leb128(&mut buf, delta << 1);
                    put_msb_aligned(&mut buf, bw, |i| {
                        (w[(i / 64) as usize] >> (i % 64)) & 1 != 0
                    });
                }
                Val::InitZ => unreachable!("only the first record is the initial one"),
            }
        }
        buf
    }
}

// ---- compression helpers --------------------------------------------------------------

fn compress_zlib(data: &[u8], level: u32) -> Vec<u8> {
    let mut e = ZlibEncoder::new(Vec::new(), Compression::new(level));
    e.write_all(data).expect("write to Vec");
    e.finish().expect("finish zlib")
}

fn compress_lz4(data: &[u8]) -> Vec<u8> {
    lz4_flex::block::compress(data)
}

/// `selectSmaller`: the compressed form only if strictly smaller.
fn select_smaller<'a>(compressed: &'a [u8], plain: &'a [u8]) -> &'a [u8] {
    if compressed.len() < plain.len() {
        compressed
    } else {
        plain
    }
}

// ---- Writer ----------------------------------------------------------------------

pub struct Writer<W: Write + Seek> {
    out: W,
    err: Option<io::Error>,
    opened: bool,
    hierarchy_buffer: Vec<u8>,
    geometry_buffer: Vec<u8>,
    header: Header,
    vars: Vec<VarInfo>,
    timestamps: Vec<u64>,
    hierarchy_finalized: bool,
    pack_type: WriterPackType,
    value_change_data_usage: u64,
    value_change_data_flush_threshold: u64,
    enum_count: u32,
    flush_pending: bool,
}

impl<W: Write + Seek> Writer<W> {
    pub fn new(out: W) -> Writer<W> {
        Writer {
            out,
            err: None,
            opened: false,
            hierarchy_buffer: Vec::new(),
            geometry_buffer: Vec::new(),
            header: Header::default(),
            vars: Vec::new(),
            timestamps: Vec::new(),
            hierarchy_finalized: false,
            pack_type: WriterPackType::Lz4,
            value_change_data_usage: 0,
            value_change_data_flush_threshold: 128 << 20,
            enum_count: 0,
            flush_pending: false,
        }
    }

    pub fn into_inner(self) -> W {
        self.out
    }

    /// `open`: reserve space for the header, written at `close`.
    pub fn open(&mut self) {
        assert!(!self.opened, "FST writer already open");
        self.opened = true;
        let zeros = vec![0u8; SHARED_BLOCK_HEADER_SIZE + HEADER_SIZE];
        self.write_out(&zeros);
    }

    fn write_out(&mut self, data: &[u8]) {
        if self.err.is_none()
            && let Err(e) = self.out.write_all(data)
        {
            self.err = Some(e);
        }
    }

    pub fn set_timescale(&mut self, timescale: i8) {
        self.header.timescale = timescale;
    }

    pub fn set_writer(&mut self, writer: &str) {
        let b = writer.as_bytes();
        let len = b.len().min(self.header.writer.len());
        self.header.writer[..len].copy_from_slice(&b[..len]);
        if len != self.header.writer.len() {
            self.header.writer[len] = 0;
        }
    }

    /// `setDate(const string_view_pair)`; must be exactly 25 characters (asctime format).
    pub fn set_date(&mut self, date: &str) {
        assert_eq!(
            date.len(),
            self.header.date.len() - 1,
            "date must be 25 characters"
        );
        self.header.date[..25].copy_from_slice(date.as_bytes());
        self.header.date[25] = 0;
    }

    pub fn set_timezero(&mut self, timezero: i64) {
        self.header.timezero = timezero;
    }

    pub fn set_writer_pack_type(&mut self, t: WriterPackType) {
        self.pack_type = t;
    }

    pub fn num_handles(&self) -> u64 {
        self.header.num_handles
    }

    // ---- hierarchy ---------------------------------------------------------------

    fn push_str0(&mut self, s: &str) {
        self.hierarchy_buffer.extend_from_slice(s.as_bytes());
        self.hierarchy_buffer.push(0);
    }

    pub fn set_scope(&mut self, scopetype: ScopeType, name: &str, comp: &str) {
        assert!(!self.hierarchy_finalized);
        self.hierarchy_buffer.push(VCD_SCOPE);
        self.hierarchy_buffer.push(scopetype as u8);
        self.push_str0(name);
        self.push_str0(comp);
        self.header.num_scopes += 1;
    }

    pub fn upscope(&mut self) {
        assert!(!self.hierarchy_finalized);
        self.hierarchy_buffer.push(VCD_UPSCOPE);
    }

    /// `setAttrBegin` (fstcpp_writer.cpp:789)
    pub fn set_attr_begin(&mut self, attrtype: AttrType, subtype: u8, attrname: &str, arg: u64) {
        assert!(!self.hierarchy_finalized);
        let subtype = match attrtype {
            AttrType::Array | AttrType::Pack if subtype > 3 => 0,
            AttrType::Enum if subtype > 15 => 0,
            _ => subtype,
        };
        self.hierarchy_buffer.push(ATTR_BEGIN);
        self.hierarchy_buffer.push(attrtype as u8);
        self.hierarchy_buffer.push(subtype);
        self.push_str0(attrname);
        put_leb128(&mut self.hierarchy_buffer, arg);
    }

    pub fn emit_enum_table_ref(&mut self, handle: EnumHandle) {
        self.set_attr_begin(
            AttrType::Misc,
            attr_sub::MISC_ENUMTABLE,
            "",
            u64::from(handle),
        );
    }

    /// `createEnumTable` (fstcpp_writer.cpp:845)
    pub fn create_enum_table(
        &mut self,
        name: &str,
        min_valbits: u32,
        literal_val_arr: &[(String, String)],
    ) -> EnumHandle {
        if name.is_empty() || literal_val_arr.is_empty() {
            return 0;
        }
        let mut s = String::new();
        s.push_str(name);
        s.push(' ');
        s.push_str(&literal_val_arr.len().to_string());
        s.push(' ');
        for (lit, _) in literal_val_arr {
            append_esc(lit, &mut s);
            s.push(' ');
        }
        for (_, val) in literal_val_arr {
            if min_valbits > 0 && (val.len() as u32) < min_valbits {
                for _ in 0..(min_valbits as usize - val.len()) {
                    s.push('0');
                }
            }
            append_esc(val, &mut s);
            s.push(' ');
        }
        s.pop(); // remove last space
        self.enum_count += 1;
        let handle = self.enum_count;
        self.set_attr_begin(
            AttrType::Misc,
            attr_sub::MISC_ENUMTABLE,
            &s,
            u64::from(handle),
        );
        handle
    }

    /// `createVar` (fstcpp_writer.cpp:103)
    pub fn create_var(
        &mut self,
        vartype: VarType,
        vardir: VarDirection,
        mut bitwidth: u32,
        name: &str,
        mut alias_handle: Handle,
    ) -> Handle {
        assert!(!self.hierarchy_finalized);
        assert!(bitwidth <= MAX_BITWIDTH);
        let mut is_real = false;
        match vartype {
            VarType::VcdReal
            | VarType::VcdRealParameter
            | VarType::VcdRealtime
            | VarType::SvShortreal => {
                is_real = true;
                bitwidth = 8; // recast to double size
            }
            VarType::GenString => bitwidth = 0,
            _ => {}
        }
        if u64::from(alias_handle) > self.header.num_handles {
            alias_handle = 0; // sanitize
        }
        let is_alias = alias_handle != 0;
        self.header.num_vars += 1;
        if !is_alias {
            self.header.num_handles += 1;
            alias_handle = self.header.num_handles as u32;
        }
        self.hierarchy_buffer.push(vartype as u8);
        self.hierarchy_buffer.push(vardir as u8);
        self.push_str0(name);
        put_leb128(&mut self.hierarchy_buffer, u64::from(bitwidth));
        put_leb128(
            &mut self.hierarchy_buffer,
            if is_alias { u64::from(alias_handle) } else { 0 },
        );
        if !is_alias {
            let geom_len = if bitwidth == 0 {
                u32::MAX
            } else if is_real {
                0
            } else {
                bitwidth
            };
            put_leb128(&mut self.geometry_buffer, u64::from(geom_len));
            self.vars.push(VarInfo::new(bitwidth, is_real));
        }
        alias_handle
    }

    // ---- waveform ----------------------------------------------------------------

    fn finalize_hierarchy(&mut self) {
        if self.hierarchy_finalized {
            return;
        }
        self.hierarchy_finalized = true;
        // as a default, use 128MB and increment when every 1M signals are defined.
        self.value_change_data_flush_threshold =
            (((self.header.num_handles.wrapping_sub(1)) >> 20) + 1) << 27;
    }

    pub fn emit_time_change(&mut self, tim: u64) {
        self.finalize_hierarchy();
        if self.value_change_data_usage > self.value_change_data_flush_threshold
            || self.flush_pending
        {
            self.flush_value_change_data_();
        }
        self.header.start_time = self.header.start_time.min(tim);
        self.header.end_time = tim;
        if self.timestamps.last() != Some(&tim) {
            self.timestamps.push(tim);
        }
    }

    fn cur_time_index(&self) -> u64 {
        (self.timestamps.len() as u64).wrapping_sub(1)
    }

    pub fn emit_value_change_u64(&mut self, handle: Handle, val: u64) {
        self.finalize_hierarchy();
        let ti = self.cur_time_index();
        let n = self.vars[handle as usize - 1].emit_u64(ti, val);
        self.value_change_data_usage += u64::from(n);
    }

    pub fn emit_value_change_words32(&mut self, handle: Handle, val: &[u32]) {
        self.finalize_hierarchy();
        let ti = self.cur_time_index();
        let n = self.vars[handle as usize - 1].emit_words32(ti, val);
        self.value_change_data_usage += u64::from(n);
    }

    /// `flushValueChangeData`: only requests a flush at the next time change.
    pub fn flush_value_change_data(&mut self) {
        self.flush_pending = true;
    }

    fn flush_value_change_data_(&mut self) {
        if self.timestamps.is_empty() {
            return;
        }
        let block = self.build_value_change_block();
        self.write_out(&block);
        for v in &mut self.vars {
            v.keep_only_the_latest_value();
        }
        let last = *self.timestamps.last().expect("non-empty");
        self.timestamps.clear();
        self.timestamps.push(last);
        self.header.num_value_change_data_blocks += 1;
        self.value_change_data_usage = 0;
        self.flush_pending = false;
    }

    /// `flushValueChangeDataConstPart_` (fstcpp_writer.cpp:520)
    fn build_value_change_block(&self) -> Vec<u8> {
        let pack = self.pack_type;
        let mut b: Vec<u8> = Vec::new();
        // 1. Block header and global fields; the length and memory use are patched below
        b.push(BLOCK_WAVE_V3);
        b.extend_from_slice(&8u64.to_be_bytes());
        b.extend_from_slice(&self.timestamps[0].to_be_bytes());
        b.extend_from_slice(&self.timestamps[self.timestamps.len() - 1].to_be_bytes());
        let memory_usage_pos = b.len();
        b.extend_from_slice(&0u64.to_be_bytes());

        // 2. Bits section
        {
            let mut bits = Vec::new();
            for v in &self.vars {
                v.dump_initial_bits(&mut bits);
            }
            let compressed;
            let selected: &[u8] = if pack == WriterPackType::NoCompression || bits.len() < 32 {
                &bits
            } else {
                compressed = compress_zlib(&bits, 4);
                select_smaller(&compressed, &bits)
            };
            put_leb128(&mut b, bits.len() as u64);
            put_leb128(&mut b, selected.len() as u64);
            put_leb128(&mut b, self.vars.len() as u64);
            b.extend_from_slice(selected);
        }

        // 3. Waves section
        let mut wave_data: Vec<Vec<u8>> =
            self.vars.iter().map(VarInfo::dump_value_changes).collect();
        let memory_usage: usize = wave_data.iter().map(Vec::len).sum();
        let mut positions = uniquify_wave_data(&mut wave_data);
        put_leb128(&mut b, self.vars.len() as u64);
        b.push(b'4');
        encode_positions_and_write_unique_wave_data(&mut b, &wave_data, &mut positions, pack);

        // 4. Position section
        {
            let begin = b.len();
            write_encoded_positions(&positions, &mut b);
            let pos_size = (b.len() - begin) as u64;
            b.extend_from_slice(&pos_size.to_be_bytes()); // Length comes AFTER data
        }

        // 5. Time section
        {
            let mut time_data = Vec::new();
            let mut prev = 0u64;
            for &t in &self.timestamps {
                put_leb128(&mut time_data, t - prev);
                prev = t;
            }
            let compressed;
            let selected: &[u8] = if pack == WriterPackType::NoCompression {
                &time_data
            } else {
                compressed = compress_zlib(&time_data, 9);
                select_smaller(&compressed, &time_data)
            };
            b.extend_from_slice(selected);
            b.extend_from_slice(&(time_data.len() as u64).to_be_bytes());
            b.extend_from_slice(&(selected.len() as u64).to_be_bytes());
            b.extend_from_slice(&(self.timestamps.len() as u64).to_be_bytes());
        }

        // 6. Patch block length and memory required
        let block_len = (b.len() - 1) as u64;
        b[1..9].copy_from_slice(&block_len.to_be_bytes());
        b[memory_usage_pos..memory_usage_pos + 8]
            .copy_from_slice(&(memory_usage as u64).to_be_bytes());
        b
    }

    // ---- close -------------------------------------------------------------------

    /// `close`; returns the first I/O error, if any.
    pub fn close(&mut self) -> io::Result<()> {
        if !self.opened {
            return Ok(());
        }
        self.opened = false;
        if self.header.date[0] == 0 {
            let d = asctime_now();
            self.set_date(&d);
        }
        if self.header.start_time == u64::MAX {
            self.header.start_time = 0;
        }
        self.flush_value_change_data_();
        self.append_geometry();
        self.append_hierarchy();
        let header = self.encode_header();
        if self.err.is_none() {
            let r = self
                .out
                .seek(SeekFrom::Start(0))
                .and_then(|_| self.out.write_all(&header));
            if let Err(e) = r {
                self.err = Some(e);
            }
        }
        if let Err(e) = self.out.flush() {
            self.err.get_or_insert(e);
        }
        match self.err.take() {
            Some(e) => Err(e),
            None => Ok(()),
        }
    }

    fn append_geometry(&mut self) {
        if self.geometry_buffer.is_empty() {
            return;
        }
        let compressed = compress_zlib(&self.geometry_buffer, 9);
        let selected = select_smaller(&compressed, &self.geometry_buffer);
        let mut b = Vec::new();
        b.push(BLOCK_GEOMETRY);
        b.extend_from_slice(&((selected.len() as u64 + 16) + 8).to_be_bytes());
        b.extend_from_slice(&(self.geometry_buffer.len() as u64).to_be_bytes());
        b.extend_from_slice(&self.header.num_handles.to_be_bytes());
        b.extend_from_slice(selected);
        self.write_out(&b);
    }

    fn append_hierarchy(&mut self) {
        if self.hierarchy_buffer.is_empty() {
            return;
        }
        let compressed = compress_lz4(&self.hierarchy_buffer);
        let mut b = Vec::new();
        b.push(BLOCK_HIER_LZ4);
        b.extend_from_slice(&((compressed.len() as u64 + 8) + 8).to_be_bytes());
        b.extend_from_slice(&(self.hierarchy_buffer.len() as u64).to_be_bytes());
        b.extend_from_slice(&compressed);
        self.write_out(&b);
    }

    /// `writeHeader_` (fstcpp_writer.cpp:276)
    fn encode_header(&self) -> Vec<u8> {
        let h = &self.header;
        let mut b = Vec::with_capacity(SHARED_BLOCK_HEADER_SIZE + HEADER_SIZE);
        b.push(BLOCK_HEADER);
        b.extend_from_slice(&(HEADER_SIZE as u64 + 8).to_be_bytes());
        b.extend_from_slice(&h.start_time.to_be_bytes());
        b.extend_from_slice(&h.end_time.to_be_bytes());
        b.extend_from_slice(&ENDIANNESS_MAGIC.to_ne_bytes());
        b.extend_from_slice(&h.writer_memory_use.to_be_bytes());
        b.extend_from_slice(&h.num_scopes.to_be_bytes());
        b.extend_from_slice(&h.num_vars.to_be_bytes());
        b.extend_from_slice(&h.num_handles.to_be_bytes());
        b.extend_from_slice(&h.num_value_change_data_blocks.to_be_bytes());
        b.push(h.timescale as u8);
        if h.writer[0] == 0 {
            let mut w = [0u8; 128];
            w[..12].copy_from_slice(b"fstcppWriter");
            b.extend_from_slice(&w);
        } else {
            b.extend_from_slice(&h.writer);
        }
        b.extend_from_slice(&h.date);
        b.extend_from_slice(&[0u8; 93]);
        b.push(0); // FileType::VERILOG
        b.extend_from_slice(&h.timezero.to_be_bytes());
        debug_assert_eq!(b.len(), SHARED_BLOCK_HEADER_SIZE + HEADER_SIZE);
        b
    }
}

/// `appendEscToString` (fstcpp_writer.cpp:764)
fn append_esc(input: &str, out: &mut String) {
    for &c in input.as_bytes() {
        match c {
            0x07 => out.push_str("\\a"),
            0x08 => out.push_str("\\b"),
            0x0c => out.push_str("\\f"),
            b'\n' => out.push_str("\\n"),
            b'\r' => out.push_str("\\r"),
            b'\t' => out.push_str("\\t"),
            0x0b => out.push_str("\\v"),
            b'\'' => out.push_str("\\'"),
            b'"' => out.push_str("\\\""),
            b'\\' => out.push_str("\\\\"),
            b'?' => out.push_str("\\?"),
            c if c > b' ' && c <= b'~' => out.push(c as char),
            c => {
                out.push('\\');
                out.push((b'0' + c / 64) as char);
                out.push((b'0' + ((c & 63) / 8)) as char);
                out.push((b'0' + (c & 7)) as char);
            }
        }
    }
}

/// `uniquifyWaveData` (fstcpp_writer.cpp:395)
fn uniquify_wave_data(data: &mut [Vec<u8>]) -> Vec<i64> {
    let mut positions = vec![0i64; data.len()];
    let mut map: std::collections::HashMap<Vec<u8>, i64> = std::collections::HashMap::new();
    for i in 0..data.len() {
        if data[i].is_empty() {
            continue;
        }
        match map.get(&data[i]) {
            Some(&orig) => {
                positions[i] = -(orig + 1);
                data[i].clear();
            }
            None => {
                map.insert(data[i].clone(), i as i64);
            }
        }
    }
    positions
}

/// `encodePositionsAndwriteUniqueWaveData` (fstcpp_writer.cpp:441)
fn encode_positions_and_write_unique_wave_data(
    out: &mut Vec<u8>,
    data: &[Vec<u8>],
    positions: &mut [i64],
    pack: WriterPackType,
) {
    let mut previous_size = 1i64;
    for i in 0..positions.len() {
        if positions[i] < 0 || data[i].is_empty() {
            continue; // duplicate, or no change
        }
        let compressed;
        let selected: &[u8] = if pack == WriterPackType::NoCompression || data[i].len() <= 32 {
            &data[i]
        } else {
            compressed = compress_lz4(&data[i]);
            select_smaller(&compressed, &data[i])
        };
        let is_compressed = !std::ptr::eq(selected.as_ptr(), data[i].as_ptr());
        let start = out.len();
        // FST spec: 0 means no compression, >0 for the size of the original data
        put_leb128(
            out,
            if is_compressed {
                data[i].len() as u64
            } else {
                0
            },
        );
        out.extend_from_slice(selected);
        positions[i] = previous_size;
        previous_size = (out.len() - start) as i64;
    }
}

/// `writeEncodedPositions` (fstcpp_writer.cpp:488)
fn write_encoded_positions(encoded: &[i64], out: &mut Vec<u8>) {
    let n = encoded.len();
    let mut i = 0;
    // arbitrary positive value so that the first negative is always != prev_negative
    let mut prev_negative = 1i64;
    while i < n {
        if encoded[i] == 0 {
            let mut run = 0u64;
            while i < n && encoded[i] == 0 {
                run += 1;
                i += 1;
            }
            put_leb128(out, run << 1);
        } else {
            let cur = encoded[i];
            let value_to_encode = if cur < 0 {
                if cur == prev_negative {
                    0
                } else {
                    prev_negative = cur;
                    cur
                }
            } else {
                cur
            };
            put_leb128_signed(out, (((value_to_encode as u64) << 1) | 1) as i64);
            i += 1;
        }
    }
}

/// `std::asctime` of the current time, in UTC (the C++ uses `localtime`).
fn asctime_now() -> String {
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    asctime_utc(secs)
}

/// `asctime` format: `Www Mmm dd hh:mm:ss yyyy\n` (25 characters).
pub fn asctime_utc(secs: u64) -> String {
    let days = (secs / 86400) as i64;
    let rem = secs % 86400;
    // civil from days (Howard Hinnant)
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = if m <= 2 { y + 1 } else { y };
    const WD: [&str; 7] = ["Thu", "Fri", "Sat", "Sun", "Mon", "Tue", "Wed"];
    const MON: [&str; 12] = [
        "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
    ];
    format!(
        "{} {}{:>3} {:02}:{:02}:{:02} {}\n",
        WD[(days.rem_euclid(7)) as usize],
        MON[(m - 1) as usize],
        d,
        rem / 3600,
        (rem % 3600) / 60,
        rem % 60,
        y
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn leb128() {
        let mut b = Vec::new();
        put_leb128(&mut b, 300);
        assert_eq!(b, [0xac, 0x02]);
        let mut b = Vec::new();
        put_leb128_signed(&mut b, -1);
        assert_eq!(b, [0x7f]);
        let mut b = Vec::new();
        put_leb128_signed(&mut b, 64);
        assert_eq!(b, [0xc0, 0x00]);
    }

    #[test]
    fn asctime_is_25_chars() {
        // 2026-10-25 12:00:00 UTC is a Sunday
        assert_eq!(asctime_utc(1_792_929_600), "Sun Oct 25 12:00:00 2026\n");
        assert_eq!(asctime_utc(0), "Thu Jan  1 00:00:00 1970\n");
    }

    #[test]
    fn msb_aligned() {
        let mut b = Vec::new();
        put_msb_aligned(&mut b, 10, |i| i == 9 || i == 0);
        assert_eq!(b, [0x80, 0x40]);
    }
}
