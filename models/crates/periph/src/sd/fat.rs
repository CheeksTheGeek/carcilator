// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! A FAT16 / FAT32 image generator and a minimal reader, for end-to-end tests that read a file through the SD card model. Written from
//! the Microsoft "FAT: General Overview of On-Disk Format" specification (`FAT_Specification.pdf`): the BPB layout of 512-byte
//! sectors, the FAT type by cluster count (below 4085 FAT12, below 65525 FAT16, else FAT32), the FAT entry values and the 32-byte
//! short-name directory entry. The root directory only; files are laid out with interleaved clusters so that following a chain is
//! needed (a contiguous layout would pass a reader that ignores the FAT).

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Fat16,
    Fat32,
}

#[derive(Clone, Debug)]
pub struct File {
    /// Short name `NAME.EXT` (upper case, at most 8 + 3 characters).
    pub name: String,
    pub data: Vec<u8>,
}

fn name83(n: &str) -> [u8; 11] {
    let (base, ext) = n.split_once('.').unwrap_or((n, ""));
    assert!(base.len() <= 8 && ext.len() <= 3 && !base.is_empty(), "not a short name: {n}");
    let mut o = [b' '; 11];
    o[..base.len()].copy_from_slice(base.to_ascii_uppercase().as_bytes());
    o[8..8 + ext.len()].copy_from_slice(ext.to_ascii_uppercase().as_bytes());
    o
}

fn le16(b: &mut [u8], at: usize, v: u16) {
    b[at..at + 2].copy_from_slice(&v.to_le_bytes());
}

fn le32(b: &mut [u8], at: usize, v: u32) {
    b[at..at + 4].copy_from_slice(&v.to_le_bytes());
}

/// Volume geometry as a reader derives it from sector 0.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Vol {
    pub kind: Kind,
    pub spc: u32,
    pub rsvd: u32,
    pub nfats: u32,
    pub fat_sz: u32,
    pub root_ent: u32,
    pub root_dir_sectors: u32,
    pub first_data: u32,
    pub total: u32,
    pub root_clus: u32,
    pub clusters: u32,
}

impl Vol {
    /// Parse sector 0 (BPB); `None` when it is not a FAT16 / FAT32 volume.
    pub fn parse(s: &[u8]) -> Option<Vol> {
        if s.len() < 512 || s[510] != 0x55 || s[511] != 0xaa {
            return None;
        }
        let g16 = |a: usize| u32::from(u16::from_le_bytes([s[a], s[a + 1]]));
        let g32 = |a: usize| u32::from_le_bytes([s[a], s[a + 1], s[a + 2], s[a + 3]]);
        if g16(11) != 512 {
            return None;
        }
        let spc = u32::from(s[13]);
        let rsvd = g16(14);
        let nfats = u32::from(s[16]);
        let root_ent = g16(17);
        let total = if g16(19) != 0 { g16(19) } else { g32(32) };
        let fat_sz = if g16(22) != 0 { g16(22) } else { g32(36) };
        if spc == 0 || nfats == 0 || fat_sz == 0 {
            return None;
        }
        let root_dir_sectors = (root_ent * 32).div_ceil(512);
        let first_data = rsvd + nfats * fat_sz + root_dir_sectors;
        let clusters = (total - first_data) / spc;
        let kind = if clusters < 4085 {
            return None; // FAT12 is not generated or read
        } else if clusters < 65525 {
            Kind::Fat16
        } else {
            Kind::Fat32
        };
        let root_clus = if kind == Kind::Fat32 { g32(44) } else { 0 };
        Some(Vol { kind, spc, rsvd, nfats, fat_sz, root_ent, root_dir_sectors, first_data, total, root_clus, clusters })
    }

    /// First sector of cluster `n`.
    pub fn cluster_sector(&self, n: u32) -> u32 {
        self.first_data + (n - 2) * self.spc
    }

    /// Sector of the FAT that holds the entry of cluster `n`, and the byte offset in it.
    pub fn fat_pos(&self, n: u32) -> (u32, usize) {
        let off = if self.kind == Kind::Fat16 { n * 2 } else { n * 4 };
        (self.rsvd + off / 512, (off % 512) as usize)
    }

    /// The FAT entry of cluster `n` out of its FAT sector.
    pub fn fat_entry(&self, sector: &[u8], n: u32) -> u32 {
        let (_, o) = self.fat_pos(n);
        match self.kind {
            Kind::Fat16 => u32::from(u16::from_le_bytes([sector[o], sector[o + 1]])),
            Kind::Fat32 => u32::from_le_bytes([sector[o], sector[o + 1], sector[o + 2], sector[o + 3]]) & 0x0fff_ffff,
        }
    }

    pub fn is_eoc(&self, e: u32) -> bool {
        match self.kind {
            Kind::Fat16 => e >= 0xfff8,
            Kind::Fat32 => e >= 0x0fff_fff8,
        }
    }
}

/// Look a short name up in the bytes of directory sectors: first cluster and size.
pub fn find_entry(dir: &[u8], name: &str) -> Option<(u32, u32)> {
    let want = name83(name);
    for e in dir.chunks_exact(32) {
        if e[0] == 0 {
            return None;
        }
        if e[0] == 0xe5 || e[11] & 0x0f == 0x0f || e[11] & 0x08 != 0 {
            continue;
        }
        if e[..11] == want {
            let hi = u32::from(u16::from_le_bytes([e[20], e[21]]));
            let lo = u32::from(u16::from_le_bytes([e[26], e[27]]));
            let size = u32::from_le_bytes([e[28], e[29], e[30], e[31]]);
            return Some(((hi << 16) | lo, size));
        }
    }
    None
}

/// Build an image of `total` sectors (a multiple of 8) with the given files in the root directory. Needs at least 4085 clusters for
/// FAT16 and 65525 for FAT32 (the generator picks the cluster size).
pub fn build(kind: Kind, total: u32, files: &[File]) -> Vec<u8> {
    let spc: u32 = if kind == Kind::Fat16 { 2 } else { 1 };
    let rsvd: u32 = if kind == Kind::Fat16 { 1 } else { 32 };
    let nfats = 2u32;
    let root_ent: u32 = if kind == Kind::Fat16 { 512 } else { 0 };
    let root_dir_sectors = (root_ent * 32).div_ceil(512);
    // FAT size: iterate until the FAT covers the clusters that remain
    let mut fat_sz = 1u32;
    loop {
        let data = total - rsvd - nfats * fat_sz - root_dir_sectors;
        let clusters = data / spc;
        let entries = clusters + 2;
        let need = if kind == Kind::Fat16 { (entries * 2).div_ceil(512) } else { (entries * 4).div_ceil(512) };
        if need <= fat_sz {
            break;
        }
        fat_sz = need;
    }
    let first_data = rsvd + nfats * fat_sz + root_dir_sectors;
    let clusters = (total - first_data) / spc;
    match kind {
        Kind::Fat16 => assert!((4085..65525).contains(&clusters), "FAT16 needs 4085 to 65524 clusters, got {clusters}"),
        Kind::Fat32 => assert!(clusters >= 65525, "FAT32 needs at least 65525 clusters, got {clusters}"),
    }
    let mut img = vec![0u8; total as usize * 512];
    // ---- boot sector and BPB
    {
        let b = &mut img[..512];
        b[0..3].copy_from_slice(&[0xeb, 0x3c, 0x90]);
        b[3..11].copy_from_slice(b"CARCSD  ");
        le16(b, 11, 512);
        b[13] = spc as u8;
        le16(b, 14, rsvd as u16);
        b[16] = nfats as u8;
        le16(b, 17, root_ent as u16);
        if total < 0x10000 && kind == Kind::Fat16 {
            le16(b, 19, total as u16);
        } else {
            le32(b, 32, total);
        }
        b[21] = 0xf8;
        if kind == Kind::Fat16 {
            le16(b, 22, fat_sz as u16);
        }
        le16(b, 24, 63);
        le16(b, 26, 255);
        match kind {
            Kind::Fat16 => {
                b[36] = 0x80;
                b[38] = 0x29;
                le32(b, 39, 0x1234_abcd);
                b[43..54].copy_from_slice(b"CARC SD    ");
                b[54..62].copy_from_slice(b"FAT16   ");
            }
            Kind::Fat32 => {
                le32(b, 36, fat_sz);
                le32(b, 44, 2);
                le16(b, 48, 1);
                le16(b, 50, 6);
                b[66] = 0x29;
                le32(b, 67, 0x1234_abcd);
                b[71..82].copy_from_slice(b"CARC SD    ");
                b[82..90].copy_from_slice(b"FAT32   ");
            }
        }
        b[510] = 0x55;
        b[511] = 0xaa;
    }
    if kind == Kind::Fat32 {
        // FSInfo (sector 1) and the backup boot sector (6)
        let boot = img[..512].to_vec();
        img[6 * 512..7 * 512].copy_from_slice(&boot);
        let fsi = &mut img[512..1024];
        le32(fsi, 0, 0x4161_5252);
        le32(fsi, 484, 0x6141_7272);
        le32(fsi, 488, 0xffff_ffff);
        le32(fsi, 492, 0xffff_ffff);
        le32(fsi, 508, 0xaa55_0000);
    }
    // ---- cluster allocation: clusters are handed out round-robin among the files so that every chain is fragmented
    let mut chains: Vec<Vec<u32>> = vec![Vec::new(); files.len()];
    let cbytes = (spc * 512) as usize;
    let need: Vec<usize> = files.iter().map(|f| f.data.len().div_ceil(cbytes).max(1)).collect();
    let mut next = if kind == Kind::Fat32 { 3u32 } else { 2u32 }; // FAT32: cluster 2 is the root directory
    loop {
        let mut any = false;
        for (i, c) in chains.iter_mut().enumerate() {
            if c.len() < need[i] {
                c.push(next);
                next += 1;
                any = true;
            }
        }
        if !any {
            break;
        }
    }
    assert!(next - 2 <= clusters, "files do not fit");
    // ---- FATs
    let fat_bytes = (fat_sz * 512) as usize;
    let mut fat = vec![0u8; fat_bytes];
    let set = |fat: &mut [u8], n: u32, v: u32| match kind {
        Kind::Fat16 => fat[n as usize * 2..n as usize * 2 + 2].copy_from_slice(&(v as u16).to_le_bytes()),
        Kind::Fat32 => fat[n as usize * 4..n as usize * 4 + 4].copy_from_slice(&(v & 0x0fff_ffff).to_le_bytes()),
    };
    let eoc = if kind == Kind::Fat16 { 0xffff } else { 0x0fff_ffff };
    set(&mut fat, 0, if kind == Kind::Fat16 { 0xfff8 } else { 0x0fff_fff8 });
    set(&mut fat, 1, eoc);
    if kind == Kind::Fat32 {
        set(&mut fat, 2, eoc);
    }
    for c in &chains {
        for w in c.windows(2) {
            set(&mut fat, w[0], w[1]);
        }
        if let Some(&l) = c.last() {
            set(&mut fat, l, eoc);
        }
    }
    for k in 0..nfats {
        let at = ((rsvd + k * fat_sz) * 512) as usize;
        img[at..at + fat_bytes].copy_from_slice(&fat);
    }
    // ---- root directory
    let mut dir = Vec::new();
    for (i, f) in files.iter().enumerate() {
        let mut e = [0u8; 32];
        e[..11].copy_from_slice(&name83(&f.name));
        e[11] = 0x20;
        let first = chains[i][0];
        le16(&mut e, 20, (first >> 16) as u16);
        le16(&mut e, 26, first as u16);
        le32(&mut e, 28, f.data.len() as u32);
        dir.extend_from_slice(&e);
    }
    let root_at = if kind == Kind::Fat16 { ((rsvd + nfats * fat_sz) * 512) as usize } else { (first_data * 512) as usize };
    img[root_at..root_at + dir.len()].copy_from_slice(&dir);
    // ---- file data
    for (i, f) in files.iter().enumerate() {
        for (j, &cl) in chains[i].iter().enumerate() {
            let at = ((first_data + (cl - 2) * spc) * 512) as usize;
            let part = &f.data[(j * cbytes).min(f.data.len())..((j + 1) * cbytes).min(f.data.len())];
            img[at..at + part.len()].copy_from_slice(part);
        }
    }
    img
}

/// Deterministic file content of `n` bytes for tests.
pub fn pattern(seed: u8, n: usize) -> Vec<u8> {
    (0..n).map(|i| (i as u8).wrapping_mul(31).wrapping_add(seed).wrapping_add((i >> 8) as u8)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn files() -> Vec<File> {
        vec![File { name: "HELLO.TXT".into(), data: pattern(1, 3000) }, File { name: "DATA.BIN".into(), data: pattern(7, 9000) }]
    }

    #[test]
    fn fat16_geometry_and_chains() {
        let img = build(Kind::Fat16, 20480, &files());
        let v = Vol::parse(&img[..512]).unwrap();
        assert_eq!(v.kind, Kind::Fat16);
        let root = &img[((v.rsvd + v.nfats * v.fat_sz) * 512) as usize..][..512];
        let (c, sz) = find_entry(root, "data.bin").unwrap();
        assert_eq!(sz, 9000);
        // fragmented: the second cluster of the file is not the next one
        let (fs, _) = v.fat_pos(c);
        let e = v.fat_entry(&img[(fs * 512) as usize..][..512], c);
        assert_ne!(e, c + 1);
        // follow the chain and compare
        let mut data = Vec::new();
        let mut n = c;
        loop {
            let s = v.cluster_sector(n) as usize * 512;
            data.extend_from_slice(&img[s..s + (v.spc * 512) as usize]);
            let (fs, _) = v.fat_pos(n);
            let e = v.fat_entry(&img[(fs * 512) as usize..][..512], n);
            if v.is_eoc(e) {
                break;
            }
            n = e;
        }
        data.truncate(sz as usize);
        assert_eq!(data, pattern(7, 9000));
    }

    #[test]
    fn fat32_geometry() {
        let img = build(Kind::Fat32, 69632, &files());
        let v = Vol::parse(&img[..512]).unwrap();
        assert_eq!(v.kind, Kind::Fat32);
        assert_eq!(v.root_clus, 2);
        let root = &img[v.cluster_sector(2) as usize * 512..][..512];
        assert!(find_entry(root, "HELLO.TXT").is_some());
        assert!(find_entry(root, "NOPE.TXT").is_none());
    }
}
