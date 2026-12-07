// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The TL rule catalogue (`OC-TL-*`). Source cited as "TL <section>" of the OpenCAPI 3.0 / 3.1 / 4.0 Transaction Layer Specifications (version 1.0 each; the sections and
//! tables cited are the same in the three unless a revision is named) or "defined here". `since()` / `changed()` give the revision history of each rule, derived from the tables
//! of `tl_ops.rs` and `tlspec.rs` where the history is a matter of tables.

use crate::tlspec::*;
use periph::rule_enum;

rule_enum! {
    /// An OpenCAPI transaction layer rule.
    pub enum TlRule {
        Opcode => ("OC-TL-1", "TL 2.2 .. 2.5, Table 2-1", "the opcode of every packet of a control flit is an operation of the sending stream (host: TL commands and responses, device: TLX commands and responses) that the revision defines, x'00' being the nop"),
        Slots => ("OC-TL-2", "TL 5.1.2, 6", "a packet occupies the slots of one location of the control flit's template and its slot count does not exceed the size of that location (a smaller packet may sit in a larger location)"),
        Template => ("OC-TL-3", "TL 6, 6.1, 6.2", "the TL template field names a template the revision defines (x'00' .. x'03' in TL 3.0, x'00' .. x'0B' in TL 3.1 and 4.0) that the receiver supports; every receiver supports x'00'"),
        Reserved => ("OC-TL-4", "TL 6", "the reserved slots of a template (unused control flit slots) are zero"),
        CreditSlot => ("OC-TL-5", "TL 2.4 return_tlx_credits, 2.5 return_tl_credits, 6.1", "a credit return packet sits only in slots 1:0 of a template that has a location of two or more slots there, and the two-slot location of template x'00' holds only a nop or a credit return"),
        VcCredit => ("OC-TL-6", "TL 3, 3.1", "a packet is sent only when a credit of its virtual channel is available; every packet except nop and the credit returns uses one, credits come from the return packets of the other side"),
        DcpCredit => ("OC-TL-7", "TL 3, 3.2, 5.1.3", "a packet with immediate data needs one data credit of its pool per 64-byte data flit, obtained atomically with the virtual channel credit"),
        CreditMax => ("OC-TL-8", "TL 3.1.3, 3.2.3, Tables 3-1, 3-2", "no virtual channel or data credit pool holds more than 64K - 1 credits (16-bit counter)"),
        CreditPool => ("OC-TL-9", "TL 3.1.1, 3.1.2, 3.2.1, 3.2.2, return_tlx_credits, return_tl_credits", "a credit return returns credits only for the virtual channels and data credit pools its direction has in the revision (TLX VC {0, 3} / {0, 2, 3}, TL VC {0, 1} / {0, 1, 2}, TLX DCP {0, 3} / {0, 2, 3}, TL DCP {0, 1}); the other fields are reserved"),
        DataRun => ("OC-TL-10", "TL 5.1.1, 5.1.3", "the data run length of a control flit equals the number of 64-byte data flits its packets bring, in packet order (at most 8)"),
        TagMatch => ("OC-TL-11", "TL 2.1, 2.4, 2.5, Table 2-1 (CAPPTag)", "a device response carries the CAPPTag of an outstanding host command of the matching kind (read responses for rd_mem / pr_rd_mem / config_read, write responses for write_mem / pr_wr_mem / config_write); none answers a command twice"),
        TagReuse => ("OC-TL-12", "TL Table 2-1 (CAPPTag retirement recommendation), defined here", "a host does not reuse a CAPPTag while a command with that tag is outstanding (the specification says should)"),
        Dlength => ("OC-TL-13", "TL 2.1, Table 2-1 (dLength, dPart)", "a response has dLength 01 / 10 / 11 and a dPart that is a multiple of its length inside the command's block; the responses to one command cover it exactly once; partial and configuration commands are answered with dLength 01 and dPart 00"),
        Rate => ("OC-TL-14", "TL 6.3, defined here (measured from the last non-null control flit)", "after a control flit the receiver's control-flit rate capability n forbids another non-null control flit for n flit times; the gap holds data flits or null control flits (template x'00' with a nop)"),
    }
}

impl TlRule {
    /// The first revision that has the rule.
    pub fn since(self) -> Rev {
        // every rule is present in all three revisions of the specification on disk
        Rev::Tl30
    }

    /// What differs between the revisions (derived from the tables where possible).
    pub fn changed(self) -> String {
        let n = |r: Rev| [Group::TlCmd, Group::TlResp, Group::TlxCmd, Group::TlxResp].map(|g| count(r, g));
        match self {
            TlRule::Opcode => {
                let (a, b, c) = (n(Rev::Tl30), n(Rev::Tl31), n(Rev::Tl40));
                format!(
                    "operations per group (host cmd / host resp / device cmd / device resp, nop included): TL 3.0 {} / {} / {} / {}; TL 3.1 {} / {} / {} / {} (adds rd_pf, pad_mem, mem_cntl, read_response.ow / .xw, mem_rd_response.ow / .xw, mem_cntl_done); TL 4.0 {} / {} / {} / {} (adds the cacheable commands and responses)",
                    a[0], a[1], a[2], a[3], b[0], b[1], b[2], b[3], c[0], c[1], c[2], c[3]
                )
            }
            TlRule::Template | TlRule::Reserved | TlRule::Slots => format!("templates: TL 3.0 {} (x'00' .. x'03'), TL 3.1 and 4.0 {} (x'00' .. x'0B': adds the metadata and inline data templates); TL 4.0 tables identical to TL 3.1", template_ids(Rev::Tl30).len(), template_ids(Rev::Tl31).len()),
            TlRule::CreditPool | TlRule::VcCredit | TlRule::DcpCredit => "TLX VC {0, 3} and TLX DCP {0, 3} in TL 3.0 / 3.1, {0, 2, 3} in TL 4.0; TL VC {0, 1} in TL 3.0 / 3.1, {0, 1, 2} in TL 4.0; TL DCP {0, 1} throughout".to_string(),
            TlRule::CreditMax | TlRule::CreditSlot => "return_tlx_credits carries TLX.vc.2 / TLX.dcp.2 and return_tl_credits TL.vc.2 only in TL 4.0 (reserved before)".to_string(),
            TlRule::Dlength | TlRule::TagMatch => "rd_mem gains the memory attribute data MAD (TL 3.1, PA granularity 32 bytes), write_mem the ordering bit Os (TL 4.0)".to_string(),
            _ => String::new(),
        }
    }
}
