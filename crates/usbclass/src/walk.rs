// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The configuration descriptor set as a tree: interfaces (every alternate setting), their class-specific descriptors, endpoints with
//! the descriptors that follow each (SuperSpeed companion, pipe usage, class-specific endpoint descriptors), interface association
//! descriptors. USB 2.0 9.5 (descriptor format, bLength / bDescriptorType first), 9.6.3 (configuration), 9.6.5 (interface),
//! 9.6.6 (endpoint); USB 3.2 9.6.7 (SuperSpeed endpoint companion); ECN IAD (interface association, `iadclasscode_r10.txt`).

use crate::bytes::B;

pub const T_DEVICE: u8 = 1;
pub const T_CONFIG: u8 = 2;
pub const T_STRING: u8 = 3;
pub const T_INTERFACE: u8 = 4;
pub const T_ENDPOINT: u8 = 5;
pub const T_IAD: u8 = 0x0B;
pub const T_BOS: u8 = 0x0F;
pub const T_CS_INTERFACE: u8 = 0x24;
pub const T_CS_ENDPOINT: u8 = 0x25;
pub const T_SS_COMPANION: u8 = 0x30;
pub const T_SSP_ISOC_COMPANION: u8 = 0x31;
pub const T_HID: u8 = 0x21;
pub const T_HID_REPORT: u8 = 0x22;

/// One endpoint with the descriptors that follow it.
#[derive(Clone, Debug, Default)]
pub struct Ep {
    pub raw: Vec<u8>,
    pub addr: u8,
    pub attr: u8,
    pub mps: u16,
    pub interval: u8,
    /// Descriptors between this endpoint and the next endpoint / interface / association descriptor.
    pub extra: Vec<Vec<u8>>,
}

impl Ep {
    pub fn number(&self) -> u8 {
        self.addr & 0xF
    }
    pub fn is_in(&self) -> bool {
        self.addr & 0x80 != 0
    }
    /// 0 control, 1 isochronous, 2 bulk, 3 interrupt.
    pub fn ty(&self) -> u8 {
        self.attr & 3
    }
    pub fn companion(&self) -> Option<&Vec<u8>> {
        self.extra.iter().find(|d| B(d).u8(1) == T_SS_COMPANION)
    }
    pub fn extra_of(&self, t: u8) -> impl Iterator<Item = &Vec<u8>> {
        self.extra.iter().filter(move |d| B(d).u8(1) == t)
    }
}

/// One alternate setting of one interface.
#[derive(Clone, Debug, Default)]
pub struct Iface {
    pub raw: Vec<u8>,
    pub num: u8,
    pub alt: u8,
    pub n_eps: u8,
    pub class: u8,
    pub sub: u8,
    pub proto: u8,
    pub name: u8,
    /// Descriptors between the interface descriptor and its first endpoint (class-specific, HID, ...).
    pub extra: Vec<Vec<u8>>,
    pub eps: Vec<Ep>,
    /// Index into [`Cfg::iads`] of the association this interface is in (it follows the IAD in the descriptor order).
    pub iad: Option<usize>,
}

impl Iface {
    pub fn extra_of(&self, t: u8) -> impl Iterator<Item = &Vec<u8>> {
        self.extra.iter().filter(move |d| B(d).u8(1) == t)
    }
}

/// An interface association descriptor.
#[derive(Clone, Debug, Default)]
pub struct Iad {
    pub raw: Vec<u8>,
    pub first: u8,
    pub count: u8,
    pub class: u8,
    pub sub: u8,
    pub proto: u8,
    pub name: u8,
}

/// A configuration descriptor set.
#[derive(Clone, Debug, Default)]
pub struct Cfg {
    pub raw: Vec<u8>,
    pub total: u16,
    pub n_ifaces: u8,
    pub value: u8,
    pub attrs: u8,
    pub max_power: u8,
    pub ifaces: Vec<Iface>,
    pub iads: Vec<Iad>,
    /// Structural problems of the set itself (a zero or overrunning bLength, wTotalLength not the length): the class rules do not
    /// repeat what the USB 2.0 checker's descriptor rules already say, they stop walking.
    pub issues: Vec<String>,
}

impl Cfg {
    pub fn parse(raw: &[u8]) -> Cfg {
        let b = B(raw);
        let mut c = Cfg { raw: raw.to_vec(), ..Default::default() };
        if b.u8(1) != T_CONFIG || b.u8(0) < 9 {
            c.issues.push("not a configuration descriptor".into());
            return c;
        }
        c.total = b.u16(2);
        c.n_ifaces = b.u8(4);
        c.value = b.u8(5);
        c.attrs = b.u8(7);
        c.max_power = b.u8(8);
        if usize::from(c.total) != raw.len() {
            c.issues.push(format!("wTotalLength {} but the set is {} bytes", c.total, raw.len()));
        }
        let mut i = usize::from(b.u8(0));
        let mut cur_iad: Option<usize> = None;
        let mut state = 0u8; // 0 nothing yet, 1 after interface, 2 after endpoint
        while i < raw.len() {
            let l = usize::from(b.u8(i));
            if l < 2 || i + l > raw.len() {
                c.issues.push(format!("descriptor at {i} has bLength {l} in a set of {} bytes", raw.len()));
                break;
            }
            let d = b.sub(i, l).bytes().to_vec();
            i += l;
            match B(&d).u8(1) {
                T_IAD if l >= 8 => {
                    cur_iad = Some(c.iads.len());
                    let x = B(&d);
                    c.iads.push(Iad { raw: d.clone(), first: x.u8(2), count: x.u8(3), class: x.u8(4), sub: x.u8(5), proto: x.u8(6), name: x.u8(7) });
                    state = 0;
                }
                T_INTERFACE if l >= 9 => {
                    let x = B(&d);
                    let mut f = Iface { raw: d.clone(), num: x.u8(2), alt: x.u8(3), n_eps: x.u8(4), class: x.u8(5), sub: x.u8(6), proto: x.u8(7), name: x.u8(8), ..Default::default() };
                    if let Some(k) = cur_iad {
                        let ia = c.iads.get(k);
                        if let Some(ia) = ia
                            && f.num >= ia.first
                            && u16::from(f.num) < u16::from(ia.first) + u16::from(ia.count)
                        {
                            f.iad = Some(k);
                        }
                    }
                    c.ifaces.push(f);
                    state = 1;
                }
                T_ENDPOINT if l >= 7 => {
                    let x = B(&d);
                    let e = Ep { raw: d.clone(), addr: x.u8(2), attr: x.u8(3), mps: x.u16(4), interval: x.u8(6), extra: Vec::new() };
                    if let Some(f) = c.ifaces.last_mut() {
                        f.eps.push(e);
                    }
                    state = 2;
                }
                _ => {
                    if let Some(f) = c.ifaces.last_mut() {
                        if state == 2 {
                            if let Some(e) = f.eps.last_mut() {
                                e.extra.push(d);
                            }
                        } else {
                            f.extra.push(d);
                        }
                    }
                }
            }
        }
        c
    }

    /// The interface descriptors of interface `num`, every alternate setting.
    pub fn alts(&self, num: u8) -> impl Iterator<Item = &Iface> {
        self.ifaces.iter().filter(move |f| f.num == num)
    }

    pub fn iface(&self, num: u8, alt: u8) -> Option<&Iface> {
        self.ifaces.iter().find(|f| f.num == num && f.alt == alt)
    }

    /// Interface numbers in order of first appearance.
    pub fn numbers(&self) -> Vec<u8> {
        let mut v: Vec<u8> = Vec::new();
        for f in &self.ifaces {
            if !v.contains(&f.num) {
                v.push(f.num);
            }
        }
        v
    }

    /// Endpoints of the interface in its alternate setting, as the `usb` host model wants them.
    pub fn host_eps(&self, active: &[(u8, u8)]) -> Vec<usb::desc::EpDesc> {
        let mut v = Vec::new();
        for f in &self.ifaces {
            if active.iter().any(|&(n, a)| n == f.num && a == f.alt) {
                for e in &f.eps {
                    v.push(usb::desc::EpDesc { address: e.addr, ty: usb::desc::EpType::from_bits(e.attr), max_packet: if e.ty() == 1 { e.mps } else { e.mps & 0x7FF }, interval: e.interval });
                }
            }
        }
        v
    }
}
