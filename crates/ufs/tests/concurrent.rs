// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! A host that keeps several tasks outstanding (different logical units, Task Tags and Initiator IDs, reads, writes with several READY TO TRANSFER UPIUs, queries,
//! NOP OUT, task management) against the device model: a conforming exchange raises nothing in the link checker (JESD220 10.6.2 j, Table 10.9: the nexus of a
//! UPIU is its Initiator ID, LUN and Task Tag; 10.7.13 data transfer rules). The same exchange with one UPIU changed (its tag, LUN or IID moved to another
//! outstanding task, dropped, repeated) must be reported. The transcript of every case is replayed as a whole.
use ufs::chk::{ChkCfg, LinkChk};
use ufs::desc::BLOCK;
use ufs::dev::{DevCfg, Device, WLUN_DEVICE, WLUN_REPORT};
use ufs::rules::Rule;
use ufs::scsi;
use ufs::upiu::{tc, tmf, Upiu};

type Tr = Vec<(bool, u64, Vec<u8>)>;

struct Rng(u64);
impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
    fn below(&mut self, n: u64) -> u64 {
        self.next() % n
    }
}

struct Task {
    tag: u8,
    lun: u8,
    iid: u8,
    write: Option<Vec<u8>>,
}

/// One session with up to `depth` commands outstanding; returns the transcript (to_dev, time, bytes).
fn workload(seed: u64, depth: usize, cmds: usize) -> Tr {
    let mut rng = Rng(seed.wrapping_mul(0x9e37_79b9_7f4a_7c15) | 1);
    let mut dev = Device::new(DevCfg::default());
    let mut tr: Tr = Vec::new();
    let mut t = 10_000_000_000u64;
    let mut live: Vec<Task> = Vec::new();
    let mut single: Option<u8> = None; // the outstanding query / NOP OUT tag
    let mut tm_live: Option<u8> = None; // the outstanding task management request
    let mut issued = 0usize;
    let mut next_tag = (rng.below(200)) as u8;
    let mut idle = 0;
    // consume the unit attentions first, one TUR per logical unit
    for (i, l) in [0u8, 1, WLUN_REPORT, WLUN_DEVICE].into_iter().enumerate() {
        let u = Upiu::command(i as u8, l, false, false, 0, &scsi::tur());
        tr.push((true, t, u.to_bytes()));
        dev.rx(t, &u.to_bytes());
        for step in 0..400 {
            t += 1_000_000;
            let o = dev.poll(t);
            let done = o.iter().any(|x| x.1[0] & 0x3f == tc::RESPONSE);
            for (rt, b) in o {
                tr.push((false, rt, b));
            }
            if done || step == 399 {
                break;
            }
        }
    }
    while (issued < cmds || !live.is_empty() || single.is_some() || tm_live.is_some()) && idle < 20_000 {
        idle += 1;
        t += 1_000_000 + rng.below(3) * 500_000;
        // issue
        if issued < cmds && live.len() < depth && rng.below(3) != 0 {
            let lun = [0u8, 1, 0, 1, WLUN_DEVICE, WLUN_REPORT][rng.below(6) as usize];
            let mut tag = next_tag % 200;
            next_tag = (next_tag + 1 + rng.below(3) as u8) % 200;
            while live.iter().any(|x| x.tag == tag && x.lun == lun) || single == Some(tag) {
                tag = (tag + 1) % 200;
            }
            let iid = rng.below(16) as u8;
            let kind = rng.below(10);
            let mut u;
            let mut write = None;
            match kind {
                0..=2 if lun <= 1 => {
                    let n = 1 + rng.below(3) as u16;
                    let lba = rng.below(5) as u32; // reads and writes use disjoint blocks: the data of a read that overlaps an unfinished write is not defined
                    u = Upiu::command(tag, lun, true, false, u32::from(n) * BLOCK, &scsi::read10(lba, n));
                }
                3..=4 if lun <= 1 => {
                    let n = 1 + rng.below(3) as u16;
                    let lba = 8 + rng.below(5) as u32;
                    u = Upiu::command(tag, lun, false, true, u32::from(n) * BLOCK, &scsi::write10(lba, n));
                    write = Some(vec![rng.next() as u8; (n as usize) * BLOCK as usize]);
                }
                5 => u = Upiu::command(tag, lun, true, false, 36, &scsi::inquiry(36)),
                6 => u = Upiu::command(tag, lun, false, false, 0, &scsi::tur()),
                7 if single.is_none() => {
                    u = Upiu::nop_out(tag);
                    single = Some(tag);
                }
                8 if single.is_none() => {
                    u = Upiu::query_req(tag, ufs::upiu::qf::READ, ufs::upiu::qop::READ_FLAG, 0x04, 0, 0);
                    single = Some(tag);
                }
                _ => u = Upiu::command(tag, lun, true, false, 8, &scsi::read_capacity10()),
            }
            if !matches!(u.code(), tc::NOP_OUT | tc::QUERY_REQ) {
                u.set_iid(iid, 0);
                live.push(Task { tag, lun, iid, write });
            }
            tr.push((true, t, u.to_bytes()));
            dev.rx(t, &u.to_bytes());
            issued += 1;
        } else if issued >= cmds / 2 && rng.below(40) == 0 && live.len() < depth {
            // a task management function that queries a task
            let tag = 200u8.wrapping_add(rng.below(40) as u8);
            if !live.iter().any(|x| x.tag == tag) && single != Some(tag) && tm_live.is_none() {
                tm_live = Some(tag);
                let lun = rng.below(2) as u8;
                let u = Upiu::tm_req(tag, lun, tmf::QUERY_TASK, u32::from(lun), 255, 0);
                tr.push((true, t, u.to_bytes()));
                dev.rx(t, &u.to_bytes());
            }
        }
        for (rt, b) in dev.poll(t) {
            tr.push((false, rt, b.clone()));
            let u = Upiu::parse(&b).unwrap();
            match u.code() {
                tc::RTT => {
                    if let Some(k) = live.iter().find(|x| x.tag == u.tag && x.lun == u.lun) {
                        let data = k.write.clone().unwrap();
                        let (off, cnt) = (u.buf_offset() as usize, u.xfer_count() as usize);
                        let mut d = Upiu::data_out(u.tag, u.lun, off as u32, &data[off..off + cnt]);
                        d.set_iid(k.iid, 0);
                        t += 500_000;
                        tr.push((true, t, d.to_bytes()));
                        dev.rx(t, &d.to_bytes());
                    }
                }
                tc::RESPONSE => live.retain(|x| !(x.tag == u.tag && x.lun == u.lun)),
                tc::NOP_IN | tc::QUERY_RESP => single = None,
                tc::TM_RESP => tm_live = None,
                _ => {}
            }
        }
    }
    if !(live.is_empty() && single.is_none() && tm_live.is_none()) {
        for (td, t, b) in tr.iter().filter(|x| x.1 >= 10_031_000_000 && x.1 < 10_090_000_000) {
            eprintln!("{} {t} {}", if *td { "->" } else { "<-" }, b.iter().take(24).map(|x| format!("{x:02x}")).collect::<String>());
        }
    }
    assert!(live.is_empty() && single.is_none() && tm_live.is_none(), "seed {seed} depth {depth}: the workload did not finish: live {:?} single {single:?} tm {tm_live:?} issued {issued}", live.iter().map(|x| (x.tag, x.lun)).collect::<Vec<_>>());
    tr
}

fn replay(tr: &Tr, drop: Option<usize>) -> Vec<Rule> {
    let mut c = LinkChk::new(ChkCfg::default());
    for (i, (td, t, b)) in tr.iter().enumerate() {
        if Some(i) != drop {
            c.upiu(*t, *td, b);
        }
    }
    c.tick(tr.last().unwrap().1 + 200_000_000);
    c.rules()
}

#[test]
fn several_outstanding_tasks_raise_nothing() {
    for seed in 1..=12u64 {
        for depth in [1usize, 3, 6] {
            let tr = workload(seed, depth, 40);
            assert_eq!(replay(&tr, None), vec![], "seed {seed} depth {depth}");
        }
    }
}

/// Moving one UPIU of a conforming exchange onto another outstanding task's nexus is reported; dropping one is reported (a RESPONSE that never came, a
/// DATA OUT that never went, a command nobody answers).
#[test]
fn a_changed_nexus_or_a_missing_upiu_is_reported() {
    let mut caught = 0;
    let mut tried = 0;
    let mut missed = std::collections::BTreeMap::new();
    for seed in 1..=6u64 {
        let tr = workload(seed, 4, 24);
        // every UPIU in turn: tag + 1 / lun swapped to the other data LUN / iid + 1 / dropped
        for k in 4..tr.len() {
            for variant in 0..4 {
                let mut tr2 = tr.clone();
                let drop = if variant == 3 { Some(k) } else { None };
                let b = &mut tr2[k].2;
                match variant {
                    0 => b[3] ^= 0x40,
                    1 => b[2] = if b[2] == 0 { 1 } else { 0 },
                    2 => b[4] ^= 0x10,
                    _ => {}
                }
                // the text bounds neither the execution time of a command nor of a query, so a RESPONSE or QUERY RESPONSE that never comes is not an error of its own
                if variant == 3 && matches!(tr[k].2[0] & 0x3f, 0x21 | 0x36) {
                    continue;
                }
                if variant == 1 && !matches!(b[0] & 0x3f, 0x01 | 0x02 | 0x21 | 0x22 | 0x31) {
                    continue;
                }
                if variant == 1 && tr[k].2[2] > 1 {
                    continue;
                }
                if variant == 2 && !matches!(b[0] & 0x3f, 0x01 | 0x02 | 0x21 | 0x22 | 0x31 | 0x24) {
                    continue;
                }
                tried += 1;
                if !replay(&tr2, drop).is_empty() {
                    caught += 1;
                } else {
                    *missed.entry((variant, tr[k].0, tr[k].2[0] & 0x3f)).or_insert(0usize) += 1;
                }
            }
        }
    }
    assert!(tried > 1000, "{tried}");
    assert_eq!(caught, tried, "{missed:?} every changed or dropped UPIU of a conforming exchange is reported");
}
