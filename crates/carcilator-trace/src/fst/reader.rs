//! A decoder for the FST files [`super::writer`] (and libfstwriter) produce.
//!
//! Not a port of anything in Verilator: it exists so tests can compare the C++ oracle's
//! file with ours by decoded content, since compressed bytes legitimately differ between
//! liblz4/zlib and `lz4_flex`/`flate2`.  It understands only what the writer emits
//! (block types 0, 3, 6, 8; binary and verilog value encodings).

use std::io::Read;

#[derive(Clone, Debug, PartialEq)]
pub enum HierItem {
    Scope {
        scope_type: u8,
        name: String,
        comp: String,
    },
    Upscope,
    Attr {
        attr_type: u8,
        subtype: u8,
        name: String,
        arg: u64,
    },
    Var {
        var_type: u8,
        dir: u8,
        name: String,
        bitwidth: u64,
        alias: u64,
    },
}

#[derive(Clone, Debug, PartialEq)]
pub struct Header {
    pub start_time: u64,
    pub end_time: u64,
    pub endian_magic: f64,
    pub writer_memory_use: u64,
    pub num_scopes: u64,
    pub num_vars: u64,
    pub num_handles: u64,
    pub num_value_change_data_blocks: u64,
    pub timescale: i8,
    pub writer: String,
    pub date: String,
    pub filetype: u8,
    pub timezero: i64,
}

/// One decoded value change.  `value` is a bit string (MSB first, characters from
/// `01xz...`) for integer variables and the 16-digit hex of the bit pattern for reals.
#[derive(Clone, Debug, PartialEq)]
pub struct Change {
    pub time: u64,
    pub handle: u32,
    pub value: String,
}

#[derive(Clone, Debug)]
pub struct FstFile {
    pub header: Header,
    pub hier: Vec<HierItem>,
    /// Per-handle geometry length (0xFFFFFFFF = string, 0 = real).
    pub geometry: Vec<u32>,
    /// Initial values of the first wave block, per handle (index 0 is handle 1).
    pub initial: Vec<String>,
    /// All value changes of all blocks, in file order.
    pub changes: Vec<Change>,
    /// Timestamps of every block, concatenated (each block starts at the previous end).
    pub block_times: Vec<Vec<u64>>,
}

struct Cur<'a> {
    d: &'a [u8],
    p: usize,
}

impl<'a> Cur<'a> {
    fn new(d: &'a [u8]) -> Self {
        Cur { d, p: 0 }
    }
    fn u8(&mut self) -> Result<u8, String> {
        let v = *self.d.get(self.p).ok_or("unexpected end")?;
        self.p += 1;
        Ok(v)
    }
    fn bytes(&mut self, n: usize) -> Result<&'a [u8], String> {
        let s = self.d.get(self.p..self.p + n).ok_or("unexpected end")?;
        self.p += n;
        Ok(s)
    }
    fn be64(&mut self) -> Result<u64, String> {
        Ok(u64::from_be_bytes(
            self.bytes(8)?.try_into().expect("8 bytes"),
        ))
    }
    fn leb(&mut self) -> Result<u64, String> {
        Ok(self.leb_raw()?.0)
    }
    /// Returns the unsigned value and the number of bits consumed (7 per byte).
    fn leb_raw(&mut self) -> Result<(u64, u32), String> {
        let mut v = 0u64;
        let mut shift = 0;
        loop {
            let b = self.u8()?;
            if shift < 64 {
                v |= u64::from(b & 0x7f) << shift;
            }
            shift += 7;
            if b & 0x80 == 0 {
                return Ok((v, shift));
            }
        }
    }
    fn cstr(&mut self) -> Result<String, String> {
        let rest = &self.d[self.p..];
        let n = rest
            .iter()
            .position(|&b| b == 0)
            .ok_or("unterminated string")?;
        let s = String::from_utf8_lossy(&rest[..n]).into_owned();
        self.p += n + 1;
        Ok(s)
    }
}

fn cstr_field(b: &[u8]) -> String {
    let n = b.iter().position(|&c| c == 0).unwrap_or(b.len());
    String::from_utf8_lossy(&b[..n]).into_owned()
}

fn zlib(data: &[u8], size: usize) -> Result<Vec<u8>, String> {
    let mut out = Vec::with_capacity(size);
    flate2::read::ZlibDecoder::new(data)
        .read_to_end(&mut out)
        .map_err(|e| e.to_string())?;
    if out.len() != size {
        return Err(format!("zlib size {} != {}", out.len(), size));
    }
    Ok(out)
}

fn parse_header(c: &mut Cur) -> Result<Header, String> {
    let start_time = c.be64()?;
    let end_time = c.be64()?;
    let endian_magic = f64::from_ne_bytes(c.bytes(8)?.try_into().expect("8 bytes"));
    let writer_memory_use = c.be64()?;
    let num_scopes = c.be64()?;
    let num_vars = c.be64()?;
    let num_handles = c.be64()?;
    let num_value_change_data_blocks = c.be64()?;
    let timescale = c.u8()? as i8;
    let writer = cstr_field(c.bytes(128)?);
    let date = cstr_field(c.bytes(26)?);
    c.bytes(93)?;
    let filetype = c.u8()?;
    let timezero = c.be64()? as i64;
    Ok(Header {
        start_time,
        end_time,
        endian_magic,
        writer_memory_use,
        num_scopes,
        num_vars,
        num_handles,
        num_value_change_data_blocks,
        timescale,
        writer,
        date,
        filetype,
        timezero,
    })
}

fn parse_hier(d: &[u8]) -> Result<Vec<HierItem>, String> {
    let mut c = Cur::new(d);
    let mut out = Vec::new();
    while c.p < d.len() {
        let t = c.u8()?;
        match t {
            254 => {
                let scope_type = c.u8()?;
                let name = c.cstr()?;
                let comp = c.cstr()?;
                out.push(HierItem::Scope {
                    scope_type,
                    name,
                    comp,
                });
            }
            255 => out.push(HierItem::Upscope),
            252 => {
                let attr_type = c.u8()?;
                let subtype = c.u8()?;
                let name = c.cstr()?;
                let arg = c.leb()?;
                out.push(HierItem::Attr {
                    attr_type,
                    subtype,
                    name,
                    arg,
                });
            }
            253 => return Err("attrend not supported".into()),
            var_type => {
                let dir = c.u8()?;
                let name = c.cstr()?;
                let bitwidth = c.leb()?;
                let alias = c.leb()?;
                out.push(HierItem::Var {
                    var_type,
                    dir,
                    name,
                    bitwidth,
                    alias,
                });
            }
        }
    }
    Ok(out)
}

#[derive(Clone, Copy)]
struct VarGeom {
    bitwidth: u32,
    is_real: bool,
}

fn bits_from_msb_aligned(bytes: &[u8], bw: u32) -> String {
    (0..bw)
        .map(|k| {
            if bytes[(k / 8) as usize] & (0x80 >> (k % 8)) != 0 {
                '1'
            } else {
                '0'
            }
        })
        .collect()
}

struct Block {
    times: Vec<u64>,
    initial: Vec<String>,
    /// (time index, handle, value)
    changes: Vec<(u64, u32, String)>,
}

/// Inverse of `writeEncodedPositions`: per-variable `0` (no change), `>0` (offset delta)
/// or `<0` (alias of variable `-(v+1)`).
fn decode_positions(d: &[u8], nvars: usize) -> Result<Vec<i64>, String> {
    let mut c = Cur::new(d);
    let mut out = Vec::with_capacity(nvars);
    let mut prev_negative = 1i64;
    while c.p < d.len() {
        let (u, nbits) = c.leb_raw()?;
        if u & 1 == 0 {
            out.extend(std::iter::repeat_n(0, (u >> 1) as usize));
        } else {
            // sign-extend from the bits consumed
            let s = if nbits < 64 {
                ((u << (64 - nbits)) as i64) >> (64 - nbits)
            } else {
                u as i64
            };
            let v = s >> 1;
            if v == 0 {
                out.push(prev_negative);
            } else {
                if v < 0 {
                    prev_negative = v;
                }
                out.push(v);
            }
        }
    }
    if out.len() != nvars {
        return Err(format!(
            "positions decode to {} entries, expected {}",
            out.len(),
            nvars
        ));
    }
    Ok(out)
}

fn parse_wave_block(payload: &[u8], vars: &[VarGeom]) -> Result<Block, String> {
    // payload excludes the type byte and the length word
    let mut c = Cur::new(payload);
    let _first = c.be64()?;
    let _last = c.be64()?;
    let _mem = c.be64()?;
    // bits section
    let ulen = c.leb()? as usize;
    let clen = c.leb()? as usize;
    let count = c.leb()? as usize;
    if count != vars.len() {
        return Err(format!(
            "bits section var count {} != {}",
            count,
            vars.len()
        ));
    }
    let raw = c.bytes(clen)?;
    let bits = if clen == ulen {
        raw.to_vec()
    } else {
        zlib(raw, ulen)?
    };
    let mut initial = Vec::new();
    let mut bp = 0usize;
    for v in vars {
        if v.is_real {
            let b: [u8; 8] = bits
                .get(bp..bp + 8)
                .ok_or("short bits")?
                .try_into()
                .expect("8");
            initial.push(format!("{:016x}", u64::from_ne_bytes(b)));
            bp += 8;
        } else {
            let n = v.bitwidth as usize;
            initial.push(
                String::from_utf8_lossy(bits.get(bp..bp + n).ok_or("short bits")?).into_owned(),
            );
            bp += n;
        }
    }
    // waves
    let wave_count = c.leb()? as usize;
    if wave_count != vars.len() {
        return Err("wave var count mismatch".into());
    }
    let mark = c.u8()?;
    if mark != b'4' {
        return Err(format!("unknown wave data version {mark}"));
    }
    let base = c.p - 1; // position of the '4'
    // trailer: time section
    let n = payload.len();
    let ts_count = u64::from_be_bytes(payload[n - 8..].try_into().expect("8")) as usize;
    let ts_clen = u64::from_be_bytes(payload[n - 16..n - 8].try_into().expect("8")) as usize;
    let ts_ulen = u64::from_be_bytes(payload[n - 24..n - 16].try_into().expect("8")) as usize;
    let ts_start = n - 24 - ts_clen;
    let raw = &payload[ts_start..n - 24];
    let tdata = if ts_clen == ts_ulen {
        raw.to_vec()
    } else {
        zlib(raw, ts_ulen)?
    };
    let mut tc = Cur::new(&tdata);
    let mut times = Vec::new();
    let mut t = 0u64;
    for _ in 0..ts_count {
        t += tc.leb()?;
        times.push(t);
    }
    // positions
    let pos_len =
        u64::from_be_bytes(payload[ts_start - 8..ts_start].try_into().expect("8")) as usize;
    let pos_start = ts_start - 8 - pos_len;
    let positions = decode_positions(&payload[pos_start..ts_start - 8], vars.len())?;
    let wave_region_end = pos_start;
    // resolve offsets
    let mut offs: Vec<Option<usize>> = vec![None; vars.len()];
    let mut off = 0usize;
    for (i, &p) in positions.iter().enumerate() {
        if p > 0 {
            off += p as usize;
            offs[i] = Some(base + off);
        }
    }
    let mut sorted: Vec<usize> = offs.iter().flatten().copied().collect();
    sorted.sort_unstable();
    let mut streams: Vec<Option<Vec<u8>>> = vec![None; vars.len()];
    for i in 0..vars.len() {
        if let Some(o) = offs[i] {
            let end = sorted
                .iter()
                .copied()
                .find(|&x| x > o)
                .unwrap_or(wave_region_end);
            let mut wc = Cur::new(&payload[o..end]);
            let orig = wc.leb()? as usize;
            let rest = &payload[o + wc.p..end];
            streams[i] = Some(if orig == 0 {
                rest.to_vec()
            } else {
                lz4_flex::block::decompress(rest, orig).map_err(|e| e.to_string())?
            });
        }
    }
    for i in 0..vars.len() {
        if positions[i] < 0 {
            let orig = (-positions[i] - 1) as usize;
            streams[i] = streams[orig].clone();
        }
    }
    let mut changes = Vec::new();
    for (i, v) in vars.iter().enumerate() {
        let Some(s) = &streams[i] else { continue };
        let mut sc = Cur::new(s);
        let mut ti = 0u64;
        let handle = i as u32 + 1;
        while sc.p < s.len() {
            let w = sc.leb()?;
            if v.is_real {
                ti += w >> 1;
                let b: [u8; 8] = sc.bytes(8)?.try_into().expect("8");
                changes.push((ti, handle, format!("{:016x}", u64::from_ne_bytes(b))));
            } else if v.bitwidth == 1 {
                if w & 1 == 0 {
                    ti += w >> 2;
                    changes.push((ti, handle, if (w >> 1) & 1 != 0 { "1" } else { "0" }.into()));
                } else {
                    ti += w >> 4;
                    let ch = b"xzhuwl-?"[((w >> 1) & 7) as usize] as char;
                    changes.push((ti, handle, ch.to_string()));
                }
            } else {
                ti += w >> 1;
                let val = if w & 1 == 0 {
                    let nb = (v.bitwidth as usize).div_ceil(8);
                    bits_from_msb_aligned(sc.bytes(nb)?, v.bitwidth)
                } else {
                    String::from_utf8_lossy(sc.bytes(v.bitwidth as usize)?).into_owned()
                };
                changes.push((ti, handle, val));
            }
        }
    }
    changes.sort_by_key(|&(ti, h, _)| (ti, h));
    Ok(Block {
        times,
        initial,
        changes,
    })
}

impl FstFile {
    pub fn parse(data: &[u8]) -> Result<FstFile, String> {
        let mut c = Cur::new(data);
        if c.u8()? != 0 {
            return Err("first block is not a header".into());
        }
        let hlen = c.be64()?;
        if hlen != 329 {
            return Err(format!("unexpected header length {hlen}"));
        }
        let header = parse_header(&mut c)?;
        let mut hier = Vec::new();
        let mut geometry = Vec::new();
        let mut waves: Vec<&[u8]> = Vec::new();
        while c.p < data.len() {
            let t = c.u8()?;
            let len = c.be64()? as usize;
            let payload = c.bytes(len - 8)?;
            match t {
                3 => {
                    let mut pc = Cur::new(payload);
                    let ulen = pc.be64()? as usize;
                    let _count = pc.be64()?;
                    let rest = &payload[pc.p..];
                    let g = if rest.len() == ulen {
                        rest.to_vec()
                    } else {
                        zlib(rest, ulen)?
                    };
                    let mut gc = Cur::new(&g);
                    while gc.p < g.len() {
                        geometry.push(gc.leb()? as u32);
                    }
                }
                6 => {
                    let mut pc = Cur::new(payload);
                    let ulen = pc.be64()? as usize;
                    let rest = &payload[pc.p..];
                    let h = lz4_flex::block::decompress(rest, ulen).map_err(|e| e.to_string())?;
                    hier = parse_hier(&h)?;
                }
                8 => waves.push(payload),
                other => return Err(format!("unsupported block type {other}")),
            }
        }
        // per-handle geometry from the (non-alias) vars, in declaration order
        let mut vars = Vec::new();
        for it in &hier {
            if let HierItem::Var {
                var_type,
                bitwidth,
                alias: 0,
                ..
            } = it
            {
                let is_real = matches!(var_type, 3 | 4 | 20 | 29);
                vars.push(VarGeom {
                    bitwidth: if is_real { 64 } else { *bitwidth as u32 },
                    is_real,
                });
            }
        }
        if vars.len() as u64 != header.num_handles || geometry.len() != vars.len() {
            return Err("handle count mismatch".into());
        }
        let mut initial = Vec::new();
        let mut changes = Vec::new();
        let mut block_times = Vec::new();
        for (bi, w) in waves.iter().enumerate() {
            let b = parse_wave_block(w, &vars)?;
            if bi == 0 {
                initial = b.initial.clone();
            }
            for (ti, h, v) in b.changes {
                changes.push(Change {
                    time: b.times[ti as usize],
                    handle: h,
                    value: v,
                });
            }
            block_times.push(b.times);
        }
        Ok(FstFile {
            header,
            hier,
            geometry,
            initial,
            changes,
            block_times,
        })
    }
}
