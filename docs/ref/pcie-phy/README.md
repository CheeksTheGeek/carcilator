# PCIe physical layer, spec-correct extraction (Gen3 .. Gen6)

Source: PCI Express Base Specification Revision 6.0 (6.0-1.0-PUB), chapter 4.2 and appendices C, J, K; cross-checked against
Revisions 3.0, 4.0 and 5.0 where the text was unchanged. Page numbers are the 6.0 page footers. Extracted text lives outside git
(`/mnt/ssd/carc-models-specs/pcie-base/phy/pcie{3,4,5,6}.txt`, `pdftotext -layout`). This file holds constants, field layouts and
short cited facts, never spec prose beyond a few words. The implementation is `crates/pcievhost/src/specphy/`; the lane checker
rules are in `rules.md` next to this file; section 6 says how it is wired.

Why this exists: the C-exact pcieVhost port (`codec_gen3.rs`, `framing_gen3.rs`) is self-consistent but not the specification at
8 GT/s and above (arbitrary scrambler seed scheme, MSB-first keystream packing, no sync-header / block structure on the wire, no
EIEOS/SDS/EDS, flit carried as a Memory Write). `specphy` is the opt-in spec-correct layer; the default path is untouched.

Rate map used by the model: Gen3 = 8.0 GT/s, Gen4 = 16.0, Gen5 = 32.0 (all 128b/130b NRZ), Gen6 = 64.0 GT/s (1b/1b, PAM4, flit mode only).

## 1. Scrambler (4.2.2.4 pp.332-333; Fig 4-18 p.334; App C.2 p.1546 (3.0: pp.811-813))

* Polynomial G(X) = X^23 + X^21 + X^16 + X^8 + X^5 + X^2 + 1. One LFSR per lane, 23 bits, reset value = lane seed.
* A byte is scrambled LSB first: keystream bit i (i = 0..7, bit 0 first on the wire) is the register's bit 22 before the i-th shift.
  Galois form: `out = r[22]; r = (r << 1) & 0x7FFFFF; if out { r ^= 0x210125 }` (mask = taps 21,16,8,5,2,0).
  App C.2 gives the same thing as closed forms (`calc_next_lfsr`, `scramble_data`); only its printed sequences are used here, as
  the KATs of section 5.
* Per-lane seed, lane number modulo 8 (p.332, identical in 3.0/4.0/5.0/6.0):
  `0:1DBFBC 1:0607BB 2:1EC760 3:18C0DB 4:010F12 5:19CFC9 6:0277CE 7:1BB807`.
  The seed uses the lane number the Lane had when the Link first entered Configuration.Idle with LinkUp=0 and does not change while
  LinkUp=1 (p.333). Fig 4-19 note p.335: lane 0 = lane 1 xor lane 7, lane 2 = lane 1 xor lane 3, lane 4 = lane 3 xor lane 5,
  lane 6 = lane 5 xor lane 7 (holds for the table above: 0607BB xor 1BB807 = 1DBFBC).
* Which symbols are scrambled (same for 8/16/32 GT/s, p.332): the 2 sync header bits are not scrambled and do not advance the LFSR;
  all 16 symbols of a Data Block are scrambled and advance it; TS1/TS2: symbol 0 bypasses, symbols 1..13 scrambled, symbols 14, 15
  bypass only when they carry a DC Balance Symbol; FTS, SDS, EIOS: all 16 bypass; EIEOS: all 16 bypass and the LFSR is
  re-initialised to the lane seed after the last symbol; SKP OS: every symbol bypasses and the LFSR does NOT advance.
  Transmitters advance the LFSR for all symbols of every OS except SKP; a receiver decides from symbol 0 of the block (SKP => no
  advance).
* Scrambling cannot be disabled in Configuration.Complete with 128b/130b; a Loopback Follower neither scrambles nor descrambles.
* 64 GT/s (4.2.3.1.2 pp.343-344): same LFSR; TS1/TS2: symbols 0 and 8 bypass, 1..6 and 9..14 scrambled, 7 and 15 bypass when they are
  DC Balance Symbols else they are scrambled parity; TS0 uses NRZ-based scrambling (not modelled here, see gaps).

## 2. 128b/130b block layer (4.2.2.1 .. 4.2.2.3 pp.318-331)

* Block = 2-bit sync header + 128-bit payload (16 symbols per lane; the SKP OS is variable). Sync header `10b` = Data Block,
  `01b` = Ordered Set Block, `00b`/`11b` undefined (framing error, may return the receiver to Unaligned). Bit order: header
  `H1H0` goes out H0 first; a symbol `S7..S0` goes out S0 first (Fig 4-11 p.319). Every lane carries the same header at the same
  time. The data stream is striped byte-wise over the lanes (symbol k of a block time on lane k mod N, Fig 4-12 p.320).
* Receiver block alignment phases Unaligned -> Aligned (EIEOS pattern) -> Locked (after SDS) (p.320-321).

### Framing tokens, non-flit mode (Table 4-4 p.322, Fig 4-13 p.323)

| token | bytes | encoding (byte 0 first) |
|---|---|---|
| IDL | 1 | `00h` |
| SDP | 2 | `F0h ACh` (`11110000b`, `10101100b`), followed by the 6-byte DLLP |
| STP | 4 | b0 = `{Len[3:0], 1111b}`, b1 = `{FP, Len[10:4]}`, b2 = `{FCRC[3:0], Seq[11:8]}`, b3 = `Seq[7:0]` |
| EDB | 4 | `C0h C0h C0h C0h` (`11000000b` x4); only legal immediately after a TLP |
| EDS | 4 | `1Fh 80h 90h 00h` (the STP shape with TLP Length = 1, FP = 1, FCRC = `1001b`, Seq = 0); only in the last DW of a block |

* TLP Length (DW) = 1 (token) + prefixes + header + payload + digest + LCRC (p.324). Length 1 is never an STP (it is the EDS). A
  nullified TLP keeps its Length and is followed directly by the 4-byte EDB, which is not counted.
* Frame CRC (C), Frame Parity (P) over L[10:0] (p.324): `C0 = L10^L7^L6^L4^L2^L1^L0`, `C1 = L10^L9^L7^L5^L4^L3^L2`,
  `C2 = L9^L8^L6^L4^L3^L2^L1`, `C3 = L8^L7^L5^L3^L2^L1^L0`, `P = xor(L[10:0], C[3:0]) = L10^L9^L8^L6^L5^L2^L0`. Polynomial form:
  (L0 X^14 + L1 X^13 + ... + L10 X^4) mod (X^4 + X + 1).
* The 4 reserved bits ahead of the sequence number are not transmitted with 128b/130b (the LCRC assumes them 0000b).
* Lengths > 1535 are PMUX packets; 1152..1535 reserved.
* Transmit rules (p.327-328): STP at lane 0 or lane 4n of a wide link, at most one per symbol time; after IDL the next STP/SDP starts
  on a future lane-0 (links x1..x4) or DW-aligned lane (x8/x16); IDL pads the rest of the DW-aligned lanes; a SKP OS or the end of
  the data stream is preceded by an EDS in the last DW of the data block (x1: lane 0 symbol times 12..15, x16: lanes 12..15 of
  symbol time 15), then the OS block, then (SKP only) a Data Block resumes. EDS then EIOS/EIEOS ends the stream.
* Receive rules (pp.328-330): STP with FCRC/FP mismatch is a framing error; length 0, 2, 3, 4, 1152..1535 are optionally framing
  errors; an OS block without a preceding EDS, a Data Block after an EDS, an undefined sync header, an OS block directly after SDS,
  a SKP OS directly followed by another OS block are all framing errors. Any framing error forces Recovery (p.331).

### Ordered sets (128b/130b)

| OS | symbols |
|---|---|
| TS1 / TS2 | Table 4-25 / 4-26 (pp.412-420): sym0 = `1Eh` (TS1) / `2Dh` (TS2); sym1 link#, sym2 lane# (PAD = `F7h`); sym3 N_FTS; sym4 data rate identifier (bit0 Flit Mode Supported, bits5:1 supported speeds, bit6 autonomous change, bit7 speed_change); sym5 training control; sym6..9 EQ info (TS1) with sym9 bit7 even parity over sym6, 7, 8 and sym9[6:0]; TS2 standard: sym6 request-EQ bits, sym7..13 = `45h`; sym10..13 = `4Ah` (TS1) / `45h`; sym14, 15 = identifier or DC Balance Symbol. |
| EIOS | 16 x `66h` (Table 4-32 p.431) |
| EIEOS | 8 GT/s: even symbols `00h`, odd `FFh` (Table 4-35); 16 GT/s: `00 00 FF FF` repeating (4-36); 32 GT/s: `00 00 00 00 FF FF FF FF` repeating (4-37) (p.432) |
| FTS | `55h 47h 4Eh C7h CCh C6h C9h 25h 6Eh ECh 88h 7Fh 80h 8Dh 8Bh 8Eh` (Table 4-40 p.438) |
| SDS | 8, 16 GT/s: `E1h` + 15 x `55h` (Table 4-41); 32 GT/s: `E1h` + 15 x `87h` (Table 4-42) (p.439) |

* SDS is sent only in Configuration.Idle, Recovery.Idle, Tx_L0s.FTS; the block after it is the first Data Block (non-flit), in
  Flit Mode a Control SKP OS must follow SDS first (p.439).
* DC Balance (p.411): per-lane running balance of the wire bits of TS1/TS2 only, cleared on exit from electrical idle and by an
  EIEOS following a Data Block; saturating +/-511 counter. If > 31 after symbol 11: symbols 14, 15 become `DFh/F7h` (reduce 0s) or
  `20h/08h` (reduce 1s); else if > 15: only symbol 15 (`F7h` / `08h`); else the normal identifiers. DC Balance Symbols bypass
  scrambling. Sync header bits and symbol 0 of TS1/TS2 are balanced and do not count.
* 1Eh/2Dh in symbol 0 of the TS also marks the TS type to the receiver; EIEOS receivers detect the 128-bit pattern for alignment.

### SKP ordered sets (4.2.8.2 pp.531-534, Tables 4-52, 4-53)

* Transmitted SKP OS is 16 symbols; received 8, 12, 16, 20 or 24. One to five groups of four SKP symbols (`AAh` at 8/16 GT/s, `99h`
  at 32 GT/s and above) then the SKP_END group.
* Standard SKP (Table 4-52): sym 4N = `E1h`; sym 4N+1 = `{DataParity, LFSR[22:16]}` after a Data Block, else `{~LFSR[22],
  LFSR[22:16]}`; sym 4N+2 = `LFSR[15:8]`; sym 4N+3 = `LFSR[7:0]`. (Polling.Compliance replaces the three with `AAh`, Error_Status,
  ~Error_Status.) The receiver reloads its LFSR from this value (p.333 note, p.533 note).
* Control SKP (Table 4-53, 16/32 GT/s non-flit and all flit-mode rates): sym 4N = `78h`; sym 4N+1 = `{DataParity, Retimer1Parity,
  Retimer2Parity, MarginCRC[4:0]}`; sym 4N+2 = `{MarginParity, margin[6:0]}`; sym 4N+3 = margin byte. Margin CRC (x^5 + x^2 + 1) over d[14:0]
  = {sym4N+3, sym4N+2[6:0]}: `C0 = d0^d3^d5^d6^d9^d10^d11^d12^d13`, `C1 = d1^d4^d6^d7^d10^d11^d12^d13^d14`,
  `C2 = d0^d2^d3^d6^d7^d8^d9^d10^d14`, `C3 = d1^d3^d4^d7^d8^d9^d10^d11`, `C4 = d2^d4^d5^d8^d9^d10^d11^d12`; Margin Parity = xor of
  C[4:0] and d[14:0] (p.534).
* Data Parity (p.531-532): even parity of the scrambled bits of all Data Block payload since the last init; init at SDS, at Recovery.Speed
  and (control SKP) after a Control SKP; with precoding it is computed before precoding (p.339 note). At 8 GT/s non-flit only the standard
  SKP exists and parity is reset by it.
* Gen3 (8 GT/s) non-flit uses the Standard SKP only; Gen4/Gen5 non-flit add the Control SKP; flit mode at 8/16/32 GT/s uses both.

## 3. Gen4 / Gen5 deltas (16.0 / 32.0 GT/s)

* Same block, scrambler, token and OS structure. Differences: EIEOS pattern (Table 4-36/4-37), SDS body `87h` at 32 GT/s, SKP symbol `99h`
  at 32 GT/s, Control SKP usable, Data Parity semantics of 4.2.8.2.
* Precoding at 32 GT/s only (4.2.2.5 pp.336-339): only scrambled bits are precoded; `y[n] = x[n] xor y[n-1]`; the "previous bit" is set to
  1b at every block boundary and then holds the last scrambled-and-precoded bit of the block (Fig 4-20); receivers de-precode (`x = y xor
  y_prev`, prev = received bit) before the descrambler. Requested by the receiver via the Transmitter Precode Request bit of EQ TS2
  (sym7 bit 0), announced by "Transmitter Precoding On" (TS1 sym7 bit 6); never below 32 GT/s. SKP parity is computed before precoding.

## 4. Gen6 flit mode, 64.0 GT/s, 1b/1b, PAM4 (4.2.3, 4.2.5, 4.2.8.3)

* No sync header, no framing tokens, no EDS (4.2.3.2 p.349). Data stream = 256-byte flits back to back; ordered sets are 16 bytes
  (TS0/TS1/TS2/EIOS/EIEOS/SDS) and the SKP OS is 40 bytes (24, 32, 40, 48, 56 received) (4.2.3.1.5 p.347). The stream is symbol-per-lane
  (8-bit symbol, `S1S0` first to the PAM4 level) (Fig 4-21 p.341).
* Flit layout (4.2.3.3 pp.351-354, Tables 4-10..4-14): bytes 0..235 TLP, 236..241 DLP0..5, 242..249 CRC0..7, 250..255 `ECC1[0] ECC2[0]
  ECC0[0] ECC1[1] ECC2[1] ECC0[1]`. Byte k is placed on lane `k mod N` at symbol time `k div N` (x16: 16 symbol times, x8: 32, x4: 64,
  x2: 128, x1: 256). ECC group of byte b is `b mod 3`.
* CRC (4.2.3.4.3 pp.384-385, App K): 8 bytes over bytes 0..241, generator g(x) = (x+a)(x+a^2)...(x+a^8) over GF(2^8) with a a root of
  x^8+x^5+x^3+x+1 (0x12B); the normative form is the 1936x64 generator matrix of Appendix K (`pci_sig_8B_crc.sv`).
* FEC (4.2.3.4.4 pp.385-387, App J): 3-way interleaved single-byte-correcting code over GF(2^8), a a root of x^8+x^4+x^3+x^2+1 (0x11D);
  per group `P = xor B_i`, `C = xor B_i * a^(84-i)` for the 84 symbols of the group (i = 0..83; the 84th symbol of group 0 is byte 249,
  groups 1 and 2 pad with zero). The sample RTL of Appendix J is normative.
* DLP bytes and flit types: Tables 4-16..4-19 pp.360-362 (flit type bits, Ack/Nak, Optimized_Update_FC, Flit_Marker).
* OS insertion (4.2.3.4.5 p.391, Table 4-21 p.392): after the data stream starts a Control SKP follows the SDS sequence, then an OS (SKP
  normally) every 748 flits (x16), 374 (x8), 187 (x4), 93 (x2), 46 (x1) with 1b/1b common clock; 74/37/18/9/4 SRIS; the 128b/130b flit
  mode halves those. The SKP is replaced by EIOS (low power) or EIEOS (recovery).
* 1b/1b ordered sets: EIOS = `0Fh F0h` alternating (Table 4-33); EIEOS = 8 x `00h` then 8 x `FFh` (Table 4-38); SDS = `B1h C6h C6h C6h`
  repeated and sent twice back to back, 16 B aligned (Table 4-43, p.439-440); TS1/TS2 (Table 4-28 pp.423-426): sym 0 and 8 = `1Bh` /
  `39h`, sym 1..6 and 9..14 = the Gen3 TS fields (link#, lane#, eq bytes 0..3, data rate id, training control) replicated in both halves,
  sym 7 / 15 = DC balance symbol (`00h` if balance > +47, `FFh` if < -47) or the scrambled byte-wise even parity of symbols 0-6 / 8-14.
  Symbol 5 is the Data Rate Identifier (bit 0 reserved) and symbol 6 the Training Control (bits 3:0: 0001b Hot Reset, 0010b Disable, 0100b
  Loopback, 1000b Compliance Receive, 1100b both; Table 4-28 p.425); `TsMsg::bytes_1b` carries them (`ctl_to_1b`). Symbol 1 of a TS2 is
  listed both as Link Number in Recovery.RcvrCfg and as Equalization Byte 0 (Tables 4-28 pp.423-424, text of 4.2.7.4.4 p.503: Flit Mode
  TS2 carries the Link number or PAD for a Lane that leaves the Link); the page images show two bullets of one cell, so the byte is decoded
  by value (defined here, `tsx::LINK_PAD_1B`): F7h = PAD, otherwise EQ Byte 0 (bits 2:0 clear) and Link 0 (rules PHY6-TS-04..06).
  Control SKP (Table 4-54 p.536): 24 bytes `F0 0F F0 0F ...`, 8 bytes SKP_END `FF F0 00 F0 FF F0 00 F0`, 8 bytes PHY payload
  (type/parity replicated four times, payload twice; Fig 4-57..4-59 are not recoverable from text extraction, see gaps).
* Scrambling 64 GT/s: see section 1. Then per lane: Gray coding on aligned 2-bit groups of scrambled symbols (`P1 = G1, P0 = G1 xor G0`,
  4.2.3.1.3 p.343), then optional precoding on 2-bit groups, then PAM4 mapping (Gray `00,01,11,10` = level 0..3, DC values -3,-1,+1,+3
  Fig 4-24 p.343).
* Precoding at 64 GT/s (4.2.3.1.4 p.345): `T[n] = (P[n] - T[n-1]) mod 4` (2-bit numbers), `P'[n] = (R[n] + R[n-1]) mod 4`; `T[n-1]` is 00b when
  the previous UI was unscrambled; TS0 bypasses precoding. Truth tables 4-7 / 4-8; worked example 4-9 (KAT below).

## 5. Known answer tests (what the tests assert and where it comes from)

| KAT | source | where |
|---|---|---|
| lane 0 LFSR sequence 1DBFBC, 498C2E, 1186E9, 0FC5AD, 7CB75D, 3D8DA2, 0ECC8F, 379717 (first 8 of 128) and last row 2833BF.. | App C.2 3.0 p.813 / 6.0 p.1547 | `specphy::scrambler` tests (full 128 compared when the extracted text is present) |
| scrambled `00h` stream 6C BD 94 98 53 C6 D8 CE 50 6A 75 C1 04 4F C3 07 ... | same | same |
| seeds, lane 0 = lane 1 ^ lane 7 etc. | p.332, Fig 4-19 | same |
| STP/EDS tokens, FCRC/FP for L = 1 (EDS token `1F 80 90 00`) | Fig 4-13 p.323 | `specphy::tokens` tests; all 2048 lengths against the polynomial form |
| SDS/EIOS/EIEOS/FTS byte tables | Tables 4-32, 4-35..4-37, 4-40..4-43 | `specphy::os` tests |
| Standard SKP LFSR bytes, Control SKP margin CRC | Tables 4-52, 4-53 | `specphy::os` tests |
| Gray + precode example (Gn 10 11 10 11 00 01 00 01 -> Tn 3 3 0 2 2 3 1 0 -> P'n 3 1 3 2 0 1 3 1 -> G'n) | Table 4-9 p.346-347 | `specphy::pam4` tests |
| GF(2^8) 0x11D power table (alpha^8 = 1D, alpha^0x32 = 05, alpha^0xff = 01 ...) | Fig 4-35 p.386 | `specphy::flit` tests |
| flit 8-byte CRC against the Appendix K reference module | App K.2 `pci_sig_8B_crc.sv` | `specphy::flit` tests (one vector computed from the appendix mask list, outside git) |

## 6. The opt-in spec mode (what is wired where)

The default engine path (C-exact, `oracle/g3.sh`) is untouched. Spec mode is selected by the shell, not by the scenario program:
`specphy::shell::SpecNode::new(runner, width)` (`b2b --spec`) sets the wrapper register `specphy::REG_EN` (240). With it set, after every
`configure_pcie` the engine (a) hands raw symbols to the shim in 128b/130b (`CodecState::spec_raw`: no engine scrambler / precoder) and
(b) publishes its coding (`PhyMode`: 128b/130b on, rate generation, flit mode, TX precoding, RX de-precoding) in `REG_MODE` (241). The
shim `specphy::link::SpecLink` sits on the lane pins of the Bus (`rx_clock` before the engine's clock, `tx_clock` after it):

* until the engine publishes 128b/130b both directions pass through (the engine runs 8b/10b itself, Polling / Configuration / the
  Recovery.Equalization TS exchange of the behavioural engine);
* TX: the engine's packet rows become the spec Data Stream (STP / SDP / EDB / EDS tokens, `stream.rs`), blocks per lane with the
  Appendix C.2 scrambler, Data Parity, 32 GT/s precoding; the stream opens with EIEOS, SDS and (16 / 32 GT/s) a Control SKP; the shim
  schedules its own SKP OS (every 372 blocks, Standard SKP, Control SKP every other one at 16 / 32 GT/s, after an EDS, never inside a
  packet) and drops the engine's legacy SKP rows; engine EIE / EIOS / TS rows become EIEOS / EIOS / TS blocks (TS fields mapped to
  Table 4-25: link / lane / N_FTS / rate / control, EQ phase + preset + FS-LF-coefficients + precode into symbols 6..9, PAD = F7h);
* RX: the receiver hunts for the EIEOS pattern (so the two ends need not switch on the same clock), descrambles per lane, parses tokens,
  and hands the engine rows in its own framing back; framing errors are recorded (`SpecLink::errors`);
* the pipeline is elastic: idle rows are dropped on transmit when the queue holds more than two blocks.

64.0 GT/s (`link6.rs`): when the engine publishes rate 6 with Flit Mode the shim carries the engine's packets as a tunnel byte
stream (`kind(1) len(2) data`, 2-byte count first) in the 236 TL bytes of 256-byte flits (the legacy engine keeps its own LCRC / sequence
numbers, so its TLPs cannot be re-laid in the spec TLP formats). Everything below is the specification: DLP bytes (IDLE flit all
zero, NOP flit with Flit Sequence Number = NEXT_TX - 1, Payload flit), 8-byte CRC, 3-way FEC, byte striping, per-lane scrambler, Gray
coding, optional precoding, PAM4 level bytes on the pins (bits `2k+1:2k` = level of the k-th 2-bit unit), 1b/1b EIEOS / SDS (twice) /
Control SKP / EIOS (receivers look at the first 8 bytes at every flit boundary, 5 of 8 matching, 4.2.3.2 p.349, instead of counting flits).

### Public flit API (`specphy::flitio`, bytes in, bytes out)

```
Dlp { usage, prior_payload, optimized, replay, seq, payload:[u8;4] }  to_bytes() -> [u8;6]   Dlp::from_bytes(&[u8;6])
build_flit(tl: &[u8] (<= 236, zero padded), &Dlp) -> [u8; 256]                  // CRC over 0..241, FEC over 0..249
parse_flit(&[u8;256]) -> Result<Parsed{tl:[u8;236], dlp:Dlp, corrected:i32}, FlitError::{Ecc|Crc}>   // FEC first, then CRC (p.352)
LaneEncoder::new(width, precode).flit(&[u8;256]) -> Vec<Vec<u8>>  // per lane wire bytes (PAM4 level bytes), width in 1,2,4,8,16
LaneDecoder::new(width, precode).flit(&[Vec<u8>]) -> [u8;256]
os_symbol(lane, byte, advance_lfsr)  reset_lfsr()  pack_levels / unpack_levels
```

Zero TL bytes are NOP TLPs. A DLP-layer / TL consumer (`crates/pcie-flit`) calls `build_flit` / `parse_flit` with its own TL bytes and
DLP fields and lets `LaneEncoder` / `LaneDecoder` (or the stripe / scrambler of its own PHY) do the wire side; `flit::stripe` /
`unstripe` are the byte striping of Tables 4-10..4-14.

### Lane checker and PIPE

`checker.rs`: `Checker128` (8 / 16 / 32 GT/s pins) and `Checker64` (64 GT/s pins), 62 rules in [`rules.md`](rules.md), each with a citation and
a negative test that must raise exactly its own id; `SpecNode::enable_check()` runs them on a node's transmit pins (`b2b --spec --check`).
`pipeblk.rs`: PIPE Rev 7.1 block mode on the 32-bit original-PIPE data path (`StartBlock`, `SyncHeader`, words of four symbols, idle words as
`ElecIdle`), `WordChecker` with `PIPE-BLK-02a..d`; `crates/pcie-pipe/tests/block.rs` runs Gen3 / Gen4 / Gen5 links over PIPE words
(`b2b --spec --pipe`).

### Spec LTSSM and trained links (`specphy::train`, `trainnode`, `tsx`)

`train::Ltssm` is the spec-mode link training state machine at slot level (one slot = one ordered set of 16 symbol times; timeouts scaled with
600 slots per model millisecond, defined here): Detect, Polling, Configuration, Recovery.RcvrLock / RcvrCfg / Speed / Equalization phases 0-3
(TS1 EQ fields, presets, coefficients, requests held 1 us, Reject of illegal coefficients, legality rules 4.2.4.1 a-d, preset table `preset_coef`
with FS=24 LF=8, defined here), Recovery.Idle, L0, the rate ladder (no 5.0 GT/s hop on the way to 8.0, EQ bypass, No-EQ negotiation), the TS2
precode request versus the TS1 "Transmitter Precoding On" bit, Modified TS / alternate protocol negotiation at 32 GT/s, and TS0 / TS1 / TS2 at
64 GT/s (half scrambling, PAM4 levels, Table 4-51 switch). `trainnode::TrainNode` puts it on lane pins (8b/10b, 128b/130b, 1b/1b codecs); two
nodes train from Detect through Gen1 L0 to Gen3 / 4 / 5 / 6 L0 with the lane checker watching every training ordered set. `FlitPort` lets a
flit layer (`crates/pcie-flit-bind::NodePort`, over `pcie-flit`) carry real flits on a trained link: in 128b/130b Flit Mode (Data Blocks, SDS
then Control SKP order) and in 64 GT/s 1b/1b with the Control SKP PHY payload of Table 4-55 (`flit::SkpPayload`).

x12 (Base 5.0 4.2.4.11 p.310): Base 6.0 4.2.5.11 p.441 lists "1, 2, 4, 8, or 16 Lanes" and no longer x12 / x32 (it is gone from the 6.0 Link Width
encodings too), so x12 is a pre-6.0 width: `Cfg::x12` lets `TrainNode` take 12 lanes (non-flit, up to 32.0 GT/s; the flit tables, `stripe` and the
64.0 GT/s checker stay at 1, 2, 4, 8, 16) and the lane checker flags a x12 wire with `PHY-WID-01` unless it was told it checks a pre-6.0 Link
(`Checker128::allow_x12`, which `TrainNode` sets for its own x12 nodes). Two x12 nodes train through every non-flit rate (test
`x12_links_train_through_every_non_flit_rate`).

Loopback (4.2.7.10, `train.rs` `LbCfg`, `Ltssm::request_loop_exit`): a Port directed as Lead (`Cfg::loop_lead`) leaves Polling.Configuration straight for
Loopback.Entry (4.2.7.3.1 "if directed") and sends TS1 with the Loopback bit (symbol 5 bit 2; 1b/1b symbol 6 code 0100b) advertising no more than its
target rate; a Follower that receives two consecutive such TS1 in Configuration.Linkwidth.Start follows. Highest common rate: 16 TS1, an EIOSQ and 1 ms
of idle for the Lead, an EIOSQ and 2 ms for the Follower, the rate changes inside the idle (real time at the rate being left, defined here:
the model counts the minimum idle times of the text in picoseconds, not in scaled model milliseconds). Compliance Receive in the Lead's TS1 sends
the Follower straight to Loopback.Active and the Lead after 2 ms. Active: the Lead sends valid data (a resynchronising TS1 / EIEOS, then idle data /
IDLE flits; a `FlitPort` supplies payload flits), the Follower retransmits the received pins unmodified (`TrainNode` echo, per lane, polarity not
modelled, SKP add / delete not needed since both clocks are the model's); four consecutive EIOS on any Follower lane or "directed" ends it; Exit:
eight EIOS (one for a 2.5 GT/s-only Port) from the Lead, 2 ms of idle on both, then Detect. Entry from Recovery with the Link up (`Ltssm::request_loopback`, 4.2.7.4.7 and 4.2.7.10.1): the directed Lead goes from L0 through Recovery.RcvrLock / RcvrCfg with the Loopback bit in its TS1 / TS2
(4.2.7.4.4 p.503), leaves Recovery.Idle for Loopback.Entry without sending idle data (4.2.7.4.7 "Idle Symbols do not have to be sent") at the rate it is at (no rate change, so no EIOS / idle: the lane
checker is told the Port became the Lead in the middle of the stream, `Checker128::set_loopback`), and the Follower takes two consecutive TS1 with the Loopback bit in Recovery.Idle (Non-Flit Mode only,
as the text says); `trainnode::tests::loopback_entry_from_recovery_at_every_non_flit_rate` runs it over the pins at 2.5 .. 32.0 GT/s with the Lead's checker clean. The "Lane under test" procedure (4.2.7.10.1 pp.522-526, LinkUp = 0, `LbCfg::lut`, `train.rs` `lb_lut`, `lb_enter_eq`, `lb_eq_exit`, `step`): the Lead directed to equalize one Lane sends the 16 TS1 (Loopback bit,
Enhanced Link Behavior Control 01b on that Lane) before the EIOSQ of its rate change, the Follower finds the Lane by the TS1 that carry the 01b (two consecutive, Configuration.Linkwidth.Start), both enter
Recovery.Equalization at 32.0 GT/s after the rate change (`perform_equalization_for_loopback`), where only the Lane under test takes part (`Ltssm::step` feeds every lane what the Lane under test receives and sends Quiet on the others,
`TrainNode::emit` turns that into per-lane electrical idle, the receiver follows the Lane under test's idle), Loopback.Entry follows with TS1 of Equalization Control 00b (and, for a 64.0 GT/s target, the Lead's 16 TS1 with 01b, EIOSQ, 1 ms and the rate
change, the Follower's EIOSQ and 2 ms, then Recovery.Equalization at 64.0 GT/s), Loopback.Active when the Lane under test received two TS1 with the Loopback bit (the Lead's valid data is then a x1 stripe on that Lane, the other Lanes idle), a timeout of the phases
goes back to Loopback.Entry (real time in this procedure, 12 / 24 / 48 ms of the specification, defined here: the model's scaled milliseconds are not used because the electrical idle of the rate change is real). Test
`trainnode::tests::loopback_equalizes_the_lane_under_test_at_32_and_64_gts` (lanes 0, 2, 3 of x4 Links, 32.0 and 64.0 GT/s targets, Lead's checker clean; the lane checkers see the Lane under test as a one-lane Link and only when it is lane 0), rules `PHY-LBK-05`, `PHY-LBK-06`
(negatives `neg_phy_lbk_05_and_06_lane_under_test`). The Lanes that are not under test in Loopback.Active (4.2.7.10.2 p.527): a Follower that entered it from Recovery.Equalization transmits the Modified Compliance Pattern on them when `transmit_modified_compliance_pattern_in_loopback` is 1b (`Ltssm::lb_mcp_lanes`; the bit is the Lead's `LbCfg::modified`, carried by its Loopback.Entry TS1 as Transmit Modified Compliance Pattern in Loopback, symbol 5 bit 5 in the model, and read by the Follower from the TS1 that directed it), otherwise they are in Electrical Idle: `TrainNode::echo_out` overlays the pattern rows (`emit_comp`, a pure function of lane and position, the same generator as Polling.Compliance) on the Lanes not under test while the Lane under test is echoed, and runs the lane checker for the pattern on them (`PHY-CMP-*`, the Lane under test's column is the generator's, not the wire's); rules `PHY-LBK-07` (idle when the bit is clear) and `PHY-LBK-08` (pattern, not idle, when it is set), negatives `neg_phy_lbk_07_modified_compliance_pattern_that_was_not_asked_for` / `neg_phy_lbk_08_idle_although_the_pattern_was_asked_for` (`TrainNode::lut_fault`), positive `the_follower_sends_the_modified_compliance_pattern_on_the_lanes_not_under_test` (32.0 and 64.0 GT/s, lanes 0 .. 3, the pattern on and off, both lane checkers silent). The Compliance Receive path of the procedure (`compliance_receive_in_the_lane_under_test_procedure`, 32.0 and 64.0 GT/s): the Lead asserts Compliance Receive in its Loopback.Entry TS1 (also before the rate change), the equalization runs on the Lane under test as before, the Follower goes to Loopback.Active on the bit alone in the slot it leaves Recovery.Equalization (the Ordered Set in progress is truncated, "does not need to transition to transmitting looped-back data on any boundary": the node switches to the echo in that very clock instead of sending an idle row, which `PHY-EI-01` had caught) and the Lead goes there 2 ms after its Loopback.Entry at the target rate. A Follower that is a Downstream Port sending its 16 TS1 with Equalization Control 00b
is modelled (`lb_from_eq`) but not tested separately. Flit Mode entry from Recovery (4.2.7.4.5 p.511): a Port in Flit Mode that leaves Recovery.RcvrCfg on eight consecutive TS2 that carry the Loopback bit in any configured Lane becomes the Follower (`rcvr_cfg`, test `trainnode::tests::loopback_entry_from_recovery_in_flit_mode` at 8.0 .. 64.0 GT/s, Lead's checker clean; the 1b/1b checker is told, not rebuilt, `Checker64::set_loopback`). Lane checker: `Checker128::with_loopback` /
`Checker64::with_loopback` (SDS / EDS / token rules dropped for the Lead, 4.2.2.6 p.340; PHY-LBK-01..04); 8b/10b Loopback at 2.5 / 5.0 GT/s is lane-checked by `Checker8`
(its Entry TS1 / EIOS rules only: no 8b/10b framing rules).

Compliance (4.2.7.2.1 / 4.2.7.2.2, `compl.rs`, `ComplCfg`): `Polling.Compliance` is entered (a) by the Enter Compliance bit of Link Control 2 at once
and without a TS1 (`ComplCfg::enter`, Target Link Speed, Compliance Preset, Enter Modified Compliance), (b) after the 24 ms timeout of Polling.Active when
a Lane saw eight consecutive TS1 with the Compliance Receive bit set and the Loopback bit clear (a test apparatus: `send_compliance_receive`), the pattern
being the Modified Compliance Pattern at the highest common rate, (c) by the compliance setting sequence of Table 4-49 (`compl::sequence`, #1 2.5 GT/s,
#2 / #3 5.0 GT/s, presets 0..10 at each higher rate, Jitter Measurement settings, 64.0 GT/s toggle settings) when no Receiver activity is seen. The rate changes
inside 1.5 ms of electrical idle after one EIOS (two at 5.0 GT/s); exits: Enter Compliance cleared, an EIOS at an Upstream Port, the electrical idle exit of
a load board (sequence entry), "if directed" (Ts1Bits entry), through eight EIOS and idle back to Polling.Active at 2.5 GT/s. Patterns, all pure functions of
(lane, position): 8b/10b Compliance (K28.5 D21.5 K28.5 D10.2, every eighth Lane delayed four symbols in 8-symbol slots) and Modified (error status pair, delay
of eight K28.5 / K28.7 symbols in 16-symbol slots, Table 4-59), 128b/130b Compliance (36 blocks, 37 at 32.0 GT/s, the two lane / preset tables with {P, ~P}),
Modified (65792 blocks: EIEOSQ, 256 Data Blocks, 255 x SKP OS carrying AAh, Error_Status, ~Error_Status) and Jitter Measurement, 1b/1b Compliance (137 blocks, the
per-lane blocks 5 / 6 as raw PAM4 levels: defined here, the text gives them in hex with Symbol 15 first), Modified, Jitter (52 UI) and High / Low Swing Toggle
Patterns. The Modified Compliance receiver locks (8b/10b: K28.5 D21.5 K28.5 D10.2; 128b/130b and 1b/1b: the EIEOS) and counts receiver errors (decode errors /
non-idle Data Block symbols; 1b/1b counts no errors), and reports Pattern Lock and the count in the error status of its own transmitted pattern. SRIS Modified
patterns, the Compliance TS1 (Setting Number in symbol 6) and the polarity-inverted lock are not modelled. Lane checkers: `Checker8` (new, `checker8.rs`: 8b/10b
Compliance / Modified Compliance, Loopback Entry TS1 / EIOS), `Checker128::with_compliance`, `Checker64::with_compliance` (PHY-CMP-01..08, PHY6-CMP-01, 02).

Per-lane independent equalization (4.2.7.4.2, `train.rs`): the phases are the Link's, but each Lane has its own `EqState`: its own requests (`Cfg::lane_cands`
lists the presets Lane `l`'s requester evaluates), the partner's reflections and Reject per lane, its own FS / LF, and its own final setting (`Ltssm::eq_result`);
the TS of every lane carry that lane's EC / preset / coefficient fields (`Ltssm::lane_in` swaps one lane's state in, so the single-lane code is unchanged and
a link whose lanes share one list behaves exactly as before). The phase moves on when every lane's search is done; the model's `stats` / `eq_log` stay Lane 0's.

Retimers (4.3, `Cfg::pseudo_port`, `retimer_detect`, `two_retimers_detect`): the model is the Execution-mode view of a Retimer: each Retimer is a pair of
Pseudo Ports (an Upstream Pseudo Port facing the Downstream Port, a Downstream Pseudo Port facing the Upstream Port), each a spec-mode `TrainNode`, and every
segment trains on its own (`retimer_chain` test: DSP - 1 or 2 Retimers - USP through 2.5 / 8.0 / 16.0 / 32.0 GT/s). At 2.5 GT/s a Pseudo Port's TS2 carry Retimer
Present (TS2 symbol 5 bit 4) and Two Retimers Present (bit 5) when the other Pseudo Port of its Retimer received a TS2 with Retimer Present (4.3.6.7 p.578; the
coupling is `Ltssm::rt_other_side`); a Port with Retimer Presence Detect Supported records them from the eight consecutive TS2 of Configuration.Complete (4.2.7.3.5.1:
`retimer_present_detected` / `two_retimers_detected`, Link Status 2). At 16.0 / 32.0 GT/s the Upstream Pseudo Port sets Retimer Equalization Extend (TS1 symbol 7 bit 7)
in Phase 2 Active (4.3.7.2.1.2) and a Port moves on from Phase 2 / 3 only after two consecutive TS1 with the bit clear (4.2.7.4.2); a Pseudo Port's equalization
timeouts are the Retimer's (Phase 2 32 ms, Phase 3 2.5 ms at 8.0 GT/s and 22 ms above, 4.3.7.2). Forwarding mode (`specphy/retfwd.rs`, 4.3.6.7 pp.577-579, 4.3.6.5): `forward_ts` rewrites a forwarded training set (FS / LF in EC 01b, preset and coefficients in EC 00b,
the Data Rate Identifier masked by the Retimer's maximum rate and Flit Mode support, Retimer Present / Two Retimers Present at 2.5 GT/s, Loopback bit cleared, Enhanced Link Behavior Control,
the parity recomputed in the wire form `forward_wire_128`), `skp_len_after` the SKP OS length step (1 symbol, 4 symbols, 8 bytes), `forward_eios` the EIOS rules of Forwarding mode with the L0p
down-size exception; the forwarding checker `PHY-RTF-01..12` compares what a Retimer received with what it sent. Test: DSP - 1 or 2 Forwarding Retimers - USP at the OS level trains to L0 at
2.5 / 8.0 / 16.0 / 32.0 GT/s with every forwarded set checked and both Ports seeing Retimer Present (and, for two, Two Retimers Present). Equalization Control 10b / 11b sets (requests and reflections)
are forwarded unmodified (defined here: Execution mode runs the equalization), TS0 is forwarded without the TS1 field rewrites, Control SKP parity: the pins forwarder `FwdLanes::with_ctl_skp_parity` rewrites the First / Second Retimer Data Parity bit (`RxParity`, `forward_ctl_skp_128`, rule `PHY-RTF-13`; 128b/130b Control SKP OS only: the model's L0 stream sends Standard SKP OS, so the test feeds a synthetic Control SKP OS; 1b/1b not parsed). L0p through a Retimer: Forwarding mode on the pins (`retfwd::FwdLanes`, 128b/130b Flit Mode): every lane's symbols and electrical idle go through after a fixed delay, the L0p slot (EIOS on the lanes being turned off, the SKP OS on the others) leaves the forwarder on the lanes it came in on (`PHY-RTF-12` on the pins: `eios_slots`, `check_eios`; `fault` is a forwarder that does not know L0p and puts the EIOS on every lane), test `trainnode::tests::l0p_through_a_forwarding_retimer_on_the_pins` (x8 -> x4 -> x8 -> x2 -> x8, DSP - forwarder - USP, flits once and in order, both lane checkers silent); the training sets cross it unmodified there (defined here: their rewriting is the OS-level `forward_ts`), and the 1b/1b slot is not parsed by `eios_slots`. Execution mode (`crates/pcie-flit-phy/src/retimer.rs`, test `tests/l0p_retimer.rs` at 16.0 and 64.0 GT/s): two Pseudo Ports (`Cfg::pseudo_port`) carry a `FlitPort` that forwards every flit through an elastic store to the other port's transmitter and watches the Link Management DLLPs: the Pseudo Port that sees the L0p Ack resizes its segment (it is the initiator of the activation), the one on the requester's side resizes when it transmits that Ack flit (it waits for the idle exit of the lanes to activate, 4.2.6.7 p.447), so the end Ports' L0p handshake crosses the Retimer unchanged and both segments follow it; when the two segments run at different widths for a while the store can run dry and the port sends a NOP flit that repeats the last Ack it forwarded (defined here, counted in `starved`; a Retimer does not own a sequence number space); the Data Link Layers see no protocol error, no replay, every TLP once and in order, all four lane checkers silent. Not modelled: Hot Reset / Disable rules, RT_LinkUp.

Retimer LTSSM (`specphy/retltssm.rs`, 4.3.5 - 4.3.7, rules `PHY-RTX-01..15`, `retltssm::check` over the Retimer's own log, each with a named negative that runs a Retimer with one `RtFault`): a Retimer is two
Pseudo Ports, each a `TrainNode` (`Cfg::pseudo_port`, real lane codecs on real pins, lane checkers on every node's transmit pins) whose slot is decided by the Retimer's controller (`TrainNode::tap`, `RtShared`).
Forwarding mode forwards what the other Pseudo Port decoded through `forward_ts` (one slot of latency, the codec's own SKP schedule, idle data regenerated; flit payload is not carried by this path, that is
`FwdLanes` on the pins) and follows the rate (RT_next_data_rate / RT_error_data_rate: the highest common Data Rate Identifier after a speed_change TS2, the rate before when none was seen). Two consecutive TS1 /
TS0 with EC = 10b on the Upstream Pseudo Port (128b/130b and 1b/1b) enter Execution mode Link Equalization (4.3.6): both Pseudo Ports adopt Recovery.Equalization in Phase 2 (`Ltssm::rt_adopt_eq`: the Upstream
Pseudo Port as the Upstream Port's requester, the Downstream Pseudo Port as the Downstream Port, the FS / LF the Retimer stored from Phase 1), run the Active phases with the 4.3.7.2 timeouts per role (Downstream: Phase 2 32 ms, Phase 3
Active 2.5 ms at 8.0 GT/s / 22 ms above; Upstream: Phase 2 Active 2.5 / 22 ms, Phase 3 32 ms; scaled model milliseconds, tolerances -0 / +4, +0.1, +1.0 ms), couple the Passive phases (the Upstream Pseudo Port holds Phase 2
Passive until the Downstream Pseudo Port completed / started Phase 3 Active; the Downstream Pseudo Port holds Phase 3 Passive until the Upstream Pseudo Port exits) and set Retimer Equalization Extend on the TS1 of the
Downstream Pseudo Port while the Upstream one is in Phase 2 Active and of the Upstream one while the Downstream one is in Phase 3 Active (16.0 GT/s and above); both return to Forwarding when the Upstream Pseudo Port exits Phase 3.
(`train.rs` `rt_*` fields: the whole-segment `Cfg::pseudo_port` chain of `retimer_chain` keeps its earlier REE / timeout behaviour, only adopted Pseudo Ports follow the text above.) A Pseudo Port that times out sends the
Retimer to Force Timeout (4.3.7.2.3): the Electrical Idle Exit pattern (EIEOS) on both for at least 1.0 ms (real time), an EIOSQ on the opposite Pseudo Port when a Receiver sees an EIOS or inferred idle, both idle for
at least 6 us, then RT_next_data_rate = RT_error_data_rate, RT_error_data_rate = 2.5 GT/s and Forwarding (the 48 ms alternative, `RtCfg::force_timeout_ps`, runs in `force_timeout_runs_to_the_48_ms_branch` and `negative_phy_rtx_18` with `RtCfg::ft_time_compression` = 100: each Force Timeout slot counts as 100 slots of real time, the 48 ms limit and the reported picoseconds are real, to within one compressed slot of 1.6 us). Execution mode Follower Loopback (4.3.7.3): two
consecutive TS1 / TS2 with the Loopback bit on either Pseudo Port make that one the Loopback Follower (`Ltssm::rt_adopt_follower`, its own 4.2.7.10 machine), the other keeps its Transmitter idle and ignores its
Receivers, Loopback.Exit sets 2.5 GT/s and both forward again. CompLoadBoard (4.3.7.1): TS1 with PAD numbers for 5 ms (scaled) and then the Compliance Pattern on a Pseudo Port (decoded as no Ordered Set, defined here) while the other
sees no idle exit: Entry (both idle, Receiver Detection on B, `RtShared::cl_receivers`), Pattern (B sends the next Table 4-49 setting from #2, not #26 and later once a TS was seen, 1.5 ms idle before a rate change), Exit (A the
Electrical Idle Exit pattern for 1 ms, B eight EIOS when it was above 2.5 GT/s and 1 ms idle, 2.5 GT/s, Forwarding). Tests (`retltssm::tests`): DSP - Retimer - USP trains through the controller to L0 at 2.5, 5.0, 8.0, 16.0 and
32.0 GT/s with every node's lane checker silent and one Link Equalization per rate from 8.0 GT/s; Force Timeout from a silent Upstream Port; Follower Loopback at 2.5, 8.0, 32.0 GT/s; CompLoadBoard with and without a Receiver.
Flit Mode and 64.0 GT/s through the controller (`flit_mode_links_train_through_the_retimer_ltssm_up_to_64_gts`, targets 8.0 .. 64.0 GT/s, one Link Equalization per rate, all four lane checkers silent): the "SDS not after EIEOS / TS" came from the two Pseudo Ports' slots not being in lockstep (a slot saw the other's last Ordered Set again and forwarded the SDS twice); each direction now has a FIFO of what the other Pseudo Port received (`fq`, an EIOS is forwarded before the rate changes, the FIFO and the last sets are dropped at the change), and the rate after a speed change is the lower of the two advertised rates (the Supported Link Speeds code of 64.0 GT/s, 10111b, does not contain the 16.0 GT/s bit: the old bitwise AND kept the Retimer at 8.0 GT/s; `forward_ts` rewrites by rate too); at 1b/1b every lane forwards the kind of Ordered Set lane 0 does (the lane receivers align at different times; lane-to-lane skew correction is not modelled). Mode switches (4.3.5 p.568): the switch to Execution mode waits until 16 TS1 followed the last EIEOS both Pseudo Ports transmitted and the Execution mode goes on counting from there (`Ltssm::rt_continue_eieos`); after the switch back the Pseudo Port repeats its last Execution training set until 16 TS1 are out (the forwarded stream waits in the FIFO), a TS1 stream of 64 gets an EIEOS; rules `PHY-RTX-16` (`check_switch` on the transmit tape, TS0 count as TS1 at 64.0 GT/s, defined here) and `PHY-RTX-17` (`check_skp`: a scheduled SKP OS or Control SKP OS directly after a SKP OS, `NodeStats::skp_in_row`), negatives with `RtFault::NoTs1Gap` / `DoubleSkp`; the Equalization Control chain of the 64.0 GT/s lane checker restarts when the stream changes over (`Ltssm::rt_chain_break`). Force Timeout: Electrical Idle is inferred only from lanes that are idle (nothing decodable is not idle); the 48 ms branch is run end to end by `force_timeout_runs_to_the_48_ms_branch` (end Ports that keep sending, 3 M slots at 8.0 GT/s, `#[ignore]`: minutes of real time, `cargo test -p pcievhost -- --ignored`), rule `PHY-RTX-18` with `negative_phy_rtx_18` (a Retimer that gives up at 24 ms). Follower Loopback at 1b/1b and on the Downstream Pseudo Port (Upstream Port as Lead): `follower_loopback_at_64_gts_and_on_the_downstream_pseudo_port`. Retimer Present / Two Retimers Present on the 8b/10b TS2 on the pins: `FwdLanes::with_retimer_present` (decode, set the bits in the Training Control symbol of every TS2, encode again with the Retimer's own running disparity, 16 symbol times of buffer), tests `the_pins_forwarder_sets_retimer_present_in_the_8b10b_ts2` (one and two Retimers, both Ports record them, `Checker8::with_retimer_port` silent) and `neg_phy_rt_03_on_the_pins_forwarder_at_8b10b` (`rtp_fault`). Not done: CompLoadBoard re-entries beyond the first and the 100 MHz toggle that advances the pattern, a Retimer's lane-to-lane skew. The Control SKP parity rewrite at 1b/1b on the pins (`FwdLanes::new_1b`, test `l0p_and_control_skp_parity_through_a_forwarding_retimer_at_64_gts`, rules
`PHY-RTF-12` and `PHY-RTF-13`) runs on the real L0 stream of a x8 Link with L0p (a Link without precoding; a precoded Link needs the Receiver's de-precoding state); the 128b/130b Control SKP OS of the model's L0 stream does not exist
(it sends Standard SKP OS), so there its test stays the synthetic one.
Lane checker: PHY-RT-01..04 (Port versus Pseudo Port pins: `Checker128::with_retimer_port`, `Checker8::with_retimer_port`).

L0p (4.2.6.7 pp.445-450, `trainnode.rs` `l0p_resize`, `train.rs` `l0p_capable`, `pcie-flit-bind` `NodePort`): L0p is negotiated in Configuration.Complete (the
Link Upconfigure / L0p Capability bit, TS2 Data Rate Identifier bit 6, `Cfg::l0p`, Flit Mode only: `Ltssm::l0p_capable`). The width itself is negotiated by the
Data Link Layer with the L0p Request / Ack / Nak DLLPs (`pcie_flit::l0p::L0pEngine`, which owns the 1 us / 2 us timers, the arbitration and the spacing rules);
`FlitPort::l0p_width` hands the agreed width (and whether this Port requested it) to the node once per flit and `NodePort` takes it from the engine's
`L0pEvent::WidthChange`. The node then carries it out on the lanes at the next SKP OS, in Flit Mode over 128b/130b (8.0 / 16.0 / 32.0 GT/s): down-size: the lanes
above the new width send an EIOS in place of the SKP OS and go to electrical idle (the pins' per-lane electrical idle mask, `PinsOut::elec_idle_out`, now carries
per-lane idle), the flit is striped over the remaining lanes, the SKP schedule follows the new flit time, the receiver takes the EIOS lanes as the new width;
up-size: the requester starts the lanes to activate with an EIEOS and TS1 (an EIEOS every 32 sets), they move to TS2 after eight TS1 / TS2 received and send the
SDS in the last block time before the SKP OS once all of them have received eight TS2 and sent sixteen after the first (4.2.6.7 p.447), the SKP OS then runs over the
wider Link and flits follow on it; the Port that did not request waits for the electrical idle exit of those lanes (the per-lane idle mask) before it starts; 24 ms
(scaled, `L0P_ACTIVATION_TIMEOUT_SLOTS`, defined here) without the lanes joining directs the LTSSM to Recovery, which, like any entry to Recovery, takes the Link back to
its configured width. Lane checker (`Checker128::clock_masked`, `PHY6-L0P-01..06`): it finds the active width from the pins (the EIOS lanes of a SKP block time,
the joining lanes' SKP OS), checks the down-size (contiguous top lanes, legal width, idle not silent, 20 ns minimum idle, TTX-IDLE-MIN) and the activating lanes'
sequence (EIEOS, TS1, TS2, SDS, SKP), and learns a joining lane's scrambler from its SKP OS. Tests: `trainnode::tests::l0p_resizes_the_link_over_the_pins` (x8 ->
x4 -> x8 -> x2 -> x8 at 8.0 / 16.0 / 32.0 GT/s with flits of a sequence port) and `crates/pcie-flit-bind/tests/l0p.rs` (the engines negotiate, TLPs cross the Link all
the time, every TLP arrives once and in order). L0p at 64.0 GT/s (1b/1b, `trainnode.rs` `skp1`, `l0p_up_units1b`, `l0p_up_rx1`, `Checker64::clock_masked`): the flit is striped over the active lanes (`stripe(flit, aw)`, 256 / aw symbols per lane, Tables 4-10..4-14), the SKP interval counts the blocks a flit takes at the active width (Table 4-21 in flits), in the SKP time the lanes being turned off send the 16-symbol EIOS where the others send the 40-symbol Control SKP OS (the EIOS lanes are idle for the other 24 symbols: the rows carry a per-lane idle mask), the lanes being activated start at a flit time with an EIEOS and TS1 / TS2 (16 symbols per unit, `l0p_ts`), then the SDS pair (Table 4-43) in the last two units before the SKP OS across the wider Link, the receive side keeps its own width (`aw_rx`: the EIOS lanes of a SKP time narrow it, the joining lanes' SDS pair plus the joined SKP OS widen it) and the lane checker finds both from the pins (`PHY6-L0P-01..06` on `Checker64`, new `PHY6-L0P-10..12`, `l0plink` on its `act_log` for `PHY6-L0P-07..09`). Tests: `trainnode::tests::l0p_at_64_gts_resizes_a_x16_link` (x16 / x8 / x4 / x2 / x1 and back), `l0p_resizes_the_link_over_the_pins` and `l0p_up_size_handshake_is_checked_from_both_directions` at target 5, `crates/pcie-flit-bind/tests/l0p.rs` (target 5, the engines negotiate and every TLP arrives once and in order), `crates/pcievhost/tests/l0p64.rs` (defects put into a recording of a real x8 down / up-size). Not modelled: the Retimer side of L0p (mandatory for Retimers in Flit Mode), the
receiver-side checks of the up-size handshake in the lane checker (it sees one direction), electrical idle exit detection other than the pins' mask, lanes that the
Configuration state turned off, and the Hardware Autonomous Width Disable logic beyond the engine's.

PIPE message bus (`crates/pcie-pipe`): `mbreg.rs` the PHY / MAC register addresses (7.1, 7.2), the LocalPresetIndex of Table 7-17 (the printed table has no 100010b at 64 GT/s) and the
coefficient packing; `mbagent.rs` the MAC's bus agent (one write group at a time, ack for every PHY write_committed); `mbhost.rs` the MAC flows (GetLocalPresetCoefficients of every rate and
preset into `train::LocalEq`, TxDeemph, RxEqEval with RxEqInProgress / InvalidRequest, Rx margining start / offset / clear / stop); `phyeq.rs` the PHY side (LocalFS / LF out of reset and
before the PhyStatus of a rate change, preset coefficients in one burst of five writes or, at 64 GT/s, two groups, Link Evaluation Feedback, margining answers per Table 8-10, 64 GT/s direction
format); `regrules.rs` the register-level checker `PIPE-REG-01..16` (`docs/ref/pipe/rules.md`, status `checked-reg`), `rules.rs` `PIPE-MB-06` with its exemption for a dynamic-preset PHY. Tests:
`crates/pcie-pipe/tests/mbeq.rs` (two nodes: Gen3 / Gen4 / Gen5 to L0 over the bus, a PHY with FS 20 / LF 6 and other preset rows, four lanes, 500 MHz, margining, 64 GT/s index, fault runs).
`ltssm` hooks: `train::LocalEq` (preset table, FS / LF, external evaluation), `Ltssm::eval_request` / `eval_response`, `tx_setting`, `eq_phase`.

PIPE: `crates/pcie-pipe/src/phy.rs` has a block-mode PHY (`Partner::Spec`, `Phy::with_node`; TxStartBlock / SyncHeader, RxStartBlock /
SyncHeader, the 8.27 TxDataValid / RxDataValid gap), `blockmac.rs` is the Rust reference MAC (reaches L0 at Gen3 / 4 / 5 against the
spec-mode partner, `PIPE-BLK-01` gap checker), `phy::enable_mac_check` runs the lane checker and word / gap checkers on the MAC's output.
`rtl/pipe_ref/pipe_blkmac.sv` is an x1 32-bit SystemVerilog MAC (Gen1 training, speed change, Equalization phases 1-3, 128b/130b blocks) with
parameters `MAX_RATE` (2 / 3 / 4 = 8.0 / 16.0 / 32.0 GT/s) and `PCLK_MHZ` (500; 1000 at 32.0 GT/s, Table 3-1 on the 32-bit path): after L0 at 8.0 GT/s it
directs the next speed change from a 128b/130b rate (RcvrLock with EIEOS and speed_change TS1, RcvrCfg with the 128b/130b EQ TS2, an EIOS block,
the PIPE rate change), equalizes at every new rate, and uses the EIEOS pattern, SKP symbol (99h) and SDS body (87h) of the rate, an EIEOSQ of two
EIEOS at 32.0 GT/s, and a Control SKP OS before the SDS (16.0 GT/s and above). Its receiver ignores blocks until an EIEOS shows the alignment
(4.2.2.1.1). `tools/pipe/run_blk.sh` builds the three rates and runs each under Carcilator against the Rust partner to L0, then one negative run per
rule: PHY-EQ-01, PHY-TS-03/04/05, PHY-EI-01, PIPE-BLK-02a, PIPE-BLK-01 (8.0 GT/s build), PHY-SDS-02, PHY-OS-01, PHY-SKP-05 (16.0 and 32.0 GT/s), PHY-SDS-01
(32.0 GT/s); a fault run counts only if its own rule id is printed with a non-zero match count.

`--skp 4` timeouts: root cause is idle-row dropping in `SpecLink` (queue backlog over 32 rows) compressing the idle time the engine and
scenario timers count. `b2b --drop-limit N` raises the limit; with it off `--skp 8` / `--skp 4` pass and only run longer.

## 7. Not extracted / gaps

* The behavioural engine still runs its own 8b/10b equalization TS exchange and commits 128b/130b afterwards (default and `--spec` engine path);
  the spec LTSSM / `TrainNode` path is separate and is what the PIPE, flit, Loopback, Compliance, L0p and Retimer tests use. The engine's single precode flag does not
  distinguish the TS2 request from the TS1 "Transmitter Precoding On" bit.
* `usercodeFlit` under `--spec` (engine path): the engine's legacy TLP / FEC bytes do not fit the spec framing; native flit carriage is provided
  through `TrainNode` + `pcie-flit` instead.
* 8b/10b training sets are lane-checked only for Loopback Entry (`PHY-LBK`), Polling.Compliance (`PHY-CMP-07/08`) and the Retimer Present bits (`PHY-RT-03/04`) by `Checker8`;
  its TS fields, SKP, framing and the 8b/10b equalization TS are not checked.
* The shim's SKP in flit mode on the engine path is Standard-only. A SKP OS waits for the packet in flight (no "delay by at most one max TLP" bound).
* Loopback: entry from Configuration.Linkwidth.Start with LinkUp = 0 (with the "Lane under test" equalization at 32.0 / 64.0 GT/s) and, Non-Flit only, from Recovery (see section 6);  no per-lane SKP add / delete in the Follower (the model's clocks are one clock), no polarity inversion.
* Compliance: no SRIS Modified patterns, no Compliance TS1 (Setting Number in symbol 6), no inverted-polarity lock, no receiver error count at 1b/1b; the per-lane 1b/1b
  blocks are raw PAM4 levels (defined here).
* L0p: 128b/130b Flit Mode and 1b/1b (64.0 GT/s) on the pins; Retimer L0p in Forwarding mode only at 128b/130b (pins delay line), in Execution mode at both, the up-size handshake is checked on the transmit side only (see the L0p paragraph of section 6).
* Retimers: the Retimer LTSSM (`retltssm.rs`) hosts one Retimer; two Retimers are two chained pairs of Pseudo Ports (`retimer_chain`) or the OS-level `retfwd` chain, not two controllers in series; see the Retimer LTSSM paragraph of section 6 for what it does not do.
  CompLoadBoard (4.3.7.1) beyond one entry: `retltssm::tests::cl_multi_run` is the compliance load board (node 3, silent, then the 100 MHz signal of 4.2.7.2.2 p.460 for about 1 ms on Lane 0, as pins) and the Device Under Test on Pseudo Port A (node 0, Enter Compliance with Setting k of Table 4-49 once the Retimer forwards and has seen 5 ms of TS1 with PAD numbers); the first entry comes from the Compliance Pattern at 2.5 GT/s, the next ones from the Port's EIOS, Electrical Idle (< 5 ms) and Electrical Idle exit at another data rate (4.3.6 p.569, `pad_eios` / `via_eios`), Pseudo Port B advances Settings #2, #3, #4 (`PHY-RTX-19`), exits on the Lanes where the load board's signal was seen (`Ltssm::rx_idle_mask`; Pseudo Port A's Electrical Idle Exit pattern goes out on those Lanes only, `PHY-RTX-20`), `PHY-RTX-21` limits the Electrical Idle behind the EIOS. `Ltssm::enter_compliance` read the TS1 count after `goto` had reset it, so an Enter Compliance entry with a rate change never sent its EIOS; it reads it before now (4.2.7.2.2 p.459).
  Retimer latency (4.3.8, Tables 4-66 / 4-67, `PHY-RTF-15` / `PHY-RTF-16`): `retfwd::latency_limit` (Table 4-66, and with SRIS Table 4-67 for the programmed Max_Payload_Size; Table 4-67 = Table 4-66 + Equation 4-3 at x1, checked in the tests), `measure_latency` (the smallest lag at which what a Lane received comes out again on the pins: the definition of 4.3.8.1), `check_latency`; the symbol path `FwdLanes` (24 Symbol Times, with the de-skew stage its Lane delays add up to the same) is inside the limits at every rate, the slot-level Retimer LTSSM (`retltssm`) forwards cut through: the receive side takes an Ordered Set in the clock its last Symbol arrives (`TrainNode::rx_tap`), a Transmitter in electrical idle starts the Ordered Set to forward at once (`tap_ready`, no slot of idle is waited out), a received SKP Ordered Set goes out as one (`TxOs::Skp`, `RxOs::CtlSkp`; the codec's own schedule only after the longest interval 4.2.8.4 allows, `Ltssm::rt_fwd_skp`), so the lag is the Ordered Set's own 16 Symbol Times (17 on the direction that crosses the Pseudo Ports in the other order of the bench; 32 / 33 for a SKP OS in L0 of non-Flit 128b/130b, the End of Data Stream block in front of it): below Table 4-66 at every rate, measured on the pins in both directions (`the_retimer_ltssms_forwarding_latency_is_below_table_4_66_at_every_rate_and_direction`: the idle exit at 2.5 .. 64.0 GT/s, the SKP Ordered Sets of the Link in L0 at 2.5 .. 32.0 GT/s; the first version's 32 and 48 Symbol Times were a one-slot standing queue and an Ordered Set that waited for the next slot).
  Flit Mode Retimer data path (`pcie_flit_bind::retimer`, `crates/pcie-flit-bind/tests/retimer_latency.rs`, `l0p_retimer.rs`): at 8.0 / 16.0 / 32.0 GT/s (128b/130b) a flit is forwarded cut through, as the 256 bytes of the wire (4.3.6.8 p.579: "Flits are forwarded with no modifications to any of the Symbols"), a Block of 16 Symbols a Lane at a time (`FlitPort::rx_chunk` / `tx_begin` / `tx_chunk`), the Transmitter re-encoding only what it always does (scrambling, sync headers, its SKP Ordered Sets, electrical idle); the Pseudo Port holds Recovery.RcvrCfg for the slots it takes to line its transmit flit framing up with the other Pseudo Port's receive framing (`FlitPort::hold_sds`, `Ltssm::rt_sds_hold`: a flit cannot start before the Block it carries does, and the Data Stream's framing is set by its SDS), forwards the SKP Ordered Sets it receives where they came in (`skp_forward` / `skp_now` / `skp_own`), and the lag of every Block is measured from its first Symbol on the pins of the Pseudo Port that received it to its first Symbol on the pins of the one that sends it (checked against the pins: a Data Block's sync header). Measured at every width x1 .. x16 and 8.0 / 16.0 / 32.0 GT/s, both directions: 32 .. 48 Symbol Times (`forward_latency_worst` 63, whatever the width), below 64 / 128 / 256 and every SRIS limit of Table 4-67, no Block asked for before it arrived, no TLP lost, lane checkers silent (x16: a flit is one Block and meets the first SKP Ordered Set of a run in the clock it asks for its first Block, a NOP flit takes its place once or twice). The measurements and counters are of the Link in L0 after both Data Link Layers are up; a Link that is being trained goes through Recovery with an L0 of a flit or two at the lower rate in between, where a flit that was being forwarded is completed as a NOP flit. A negative test (`a_retimer_that_does_not_line_its_framing_up_is_phy_rtf_15_at_8_gts`) turns the alignment off: a flit waits for its first Block and then for its own start, over the "less than 64" of 8.0 GT/s at x1, `PHY-RTF-15`. At 64.0 GT/s (1b/1b) the flit is forwarded cut through as well (`FlitPort::set_cut` is on for every coding but 8b/10b; 16 Symbols a Lane per step, the Control SKP OS of 40 Symbols, `FORWARD_BLOCKS_1B` = 4 Blocks of lead because the SKP OS is 3 Blocks long, the SDS pair and Control SKP OS give `hold_sds` a lead of 72 Symbols): measured at x1 .. x16, both directions, 72 .. 120 Symbol Times (`forward_latency_worst` 135, whatever the width), below Table 4-66's 512 and below every limit of Table 4-67 (258 .. 310) at every width, x1 with SRIS included (the whole-flit store this replaces: `2 x flit - 2` = 510 at x1, inside 512, over 258 .. 310; `a_whole_flit_store_at_64_gts_x1_would_be_over_the_sris_limit`). The faults that kept it off, each found with a small trace: (a) an x1 Link did not reach L0, and (c) x8 left an IDLE flit after a non-IDLE one (`PHY6-DLP-04`, the L0p test at 64.0 GT/s): one cause. The Pseudo Ports hold Recovery.RcvrCfg until the framings line up (up to 50k clocks when the two segments equalize at different times), the end Port that is already in Recovery.Idle gets the partner's TS2 every 16 Symbols but takes one event per slot, and a slot of IDLE flits is 256 Symbol Times at x1: a standing queue of thousands of TS2 that took 600k clocks to drain (x1: the Link was up after 820k clocks, ended by the 2 ms timeout of Recovery.Idle), and at x8 an end Port that came out of Recovery.Idle late. In Recovery.Idle at 1b/1b only the last of a run of training sets is kept now (any of them clears the count of IDLE flits, so nothing is lost; the same change at 128b/130b moved a Recovery.Idle timeout of the L0p test into a race with the segment that is a speed change behind, so it is not applied there). (b) x16 "112 against 63": the bound was the 128b/130b one, a SKP OS of the transmitter's own moves the framing by 40 Symbols at 1b/1b, not 16. (d) a first forwarded flit a whole flit time late (x2: 208 .. 248 Symbol Times): a flit that was part way in when the Port reached L0 was handed to the data path in one burst when the cut-through switch came on (the 128b/130b receiver decides at the first Block of a flit, `cut_rx`; the 1b/1b one decides at the first unit of a flit, `TrainNode::fl_cut`), so the first forwarded flit was there a flit time after the transmit framing, lined up to the flit it came from, asked for it. The L0p request timer holds: 2 x 2 Retimers x latency + two flit times is below 1 us at every rate and width (`l0p_round_trip_ns`; 4.3.8.3: the round trip is four times the specified latency with two Retimers, the responder has 1 us of the 2 us of 4.2.6.7 p.446), and `l0p_retimer.rs` runs the width changes through the data path with no request abandoned and no late response. (A faster partner finishing the up-size receive side before the transmit side did made `TrainNode::l0p_up_blocks` panic; the transmit side now takes a finished receive side as seen.)
  Lane-to-Lane de-skew of the Retimer (4.3.1 p.565 "Forwarded Symbols must always be de-skewed when more than one Lane is forwarding Symbols (including upconfigure cases)", 4.3.6.5 p.573): `retfwd::Deskew` (`FwdLanes::with_deskew(coding, lrx_skew_symbols(rate))`) on the pins forwarder, a delay line per Lane set from the markers of 4.2.5.12 (`PHY-RTF-14`, `check_deskew`; 8b/10b, 128b/130b and 1b/1b; the Lane that joins later is aligned on the forwarding Lanes' markers, one with more than LRX-SKEW is not forwarded); the slot-level Retimer LTSSM (`retltssm.rs`) works on lanes that are aligned already.
* x12: non-flit up to 32.0 GT/s on a uniform x12 link; negotiating a x12 Link between a wider and a narrower Port (lane count mismatch) is not modelled.
* Per-lane equalization: the phases are the Link's (they move when every lane is done); the Lane's evaluation function is the model's `train::score` without the message bus, the PHY's Figure of Merit with it (a model function, `mbreg::fom_of`).
* PIPE message bus (7.1.16, 8.29, 9.7 .. 9.10): modelled for a PHY with dynamic preset coefficients (`PhyCfg::mb_eq`, `BlockMacCfg::mb_eq`, SV `+PIPE_MBEQ=1|alt`); the PHY's
  transmitter is not electrical (TxDeemph is recorded, `Phy::eq_lane`), 128 GT/s presets: the LocalPresetIndex encodings 101101b..110111b (Rate 6, PIPE 7.1 Table 7-17, PCIe 7 preliminary) are defined in `mbreg::preset_index` / `index_preset`; the PHY model has no 128 GT/s table (the LTSSM stops at 64 GT/s, PCIe 7.0 is not in the specifications at hand, and PIPE 7.1 names LocalG7FS / LocalG7LF only in its revision history, with no register address) so it does not answer such a request; the SV MAC requests presets, then once a coefficient request that cannot be legal, so its InvalidRequest path runs (see below),
  the Table 8-9 groups MAC Rx Status 0/1 and 2/3 are not identified unambiguously and not checked, the timing of a TxDeemph reaching the pins (128 ns) is not checked, there is no MAC-side Rx margining in the SV MAC (the Rust host drives it).
  The SV MAC is x1, 32-bit, DSP role; the builds `r2` / `r3` / `r4` go 2.5 -> 8.0 -> 16.0 -> 32.0 GT/s (no 5.0 GT/s hop on the way, like the Rust MAC and the rate ladder), the build `r1` (`BLK_MAXR=1`, `MAX_RATE = 1`) is the 5.0 GT/s hop: 2.5 -> 5.0 GT/s in 8b/10b words on the 32-bit path (Table 3-1 N = 4 at 500 MHz), Recovery.RcvrLock / RcvrCfg / Idle at 5.0 GT/s, no equalization (the message bus presets are not read: `GetLocalPresetCoefficients` 0), the PHY's `partner final` line must show the spec-mode partner at rate 1 too. The 8b/10b lane checker (`Checker8`, `PHY-RT-03/04` and the Loopback / Compliance entry rules) now watches what the MAC sends at 2.5 / 5.0 GT/s as well (`Phy::enable_mac_check`); in L0 (and in Configuration.Idle / Recovery.Idle) at 2.5 and 5.0 GT/s it sends a SKP OS (COM, three SKP) every 1316 Symbol Times (4.2.8.4 p.540: one scheduled every 1180 to 1538), checked by `Checker8::with_l0_skp` (`PHY-SKP-06` the shape, `PHY-SKP-07` none later than 1538 Symbol Times (+3 for the word alignment) unless a packet or Ordered Set is in progress, `PHY-SKP-08` not more often than every 1180 on average); `run_blk.sh` holds L0 at 2.5 GT/s for `+L0UNITS=800` (12800 Symbol Times) and at the last rate for `+HOLD`, requires the SKP OS counts, and runs faults 27 (none), 28 (one per 100 Symbol Times) and 29 (a data symbol in place of the third SKP) in `r1` and `r2`. The 5.0 GT/s negative runs: faults 23 RxStandby deasserted before the rate change's PhyStatus (`PIPE-RATE-03`, 8.4.1), 24 the rate changes with TxElecIdle low (`PIPE-RATE-01`), 25 the 8.0 GT/s TxDataValid cadence at 5.0 GT/s (`PIPE-DV-01`), 26 Retimer Present in the TS2 of a Port at 2.5 GT/s (`PHY-RT-04`, run in `r1` and `r2`).
  InvalidRequest (PIPE 7.1.7 Table 7-8, Figure 9-14): at the end of phase 3 of every rate the MAC sends one coefficient request (EC 11b, use preset clear, pre-cursor = FS, cursor 0: breaks 4.2.4.1 rules a to d); the partner reflects it with Reject Coefficient Values, the MAC then writes Rx Control3 = RxEqInProgress | InvalidRequest (RxEqEval low), asks again for an evaluation of the last valid setting with RxEqEval | RxEqInProgress (InvalidRequest cleared in the same write, "the write to deassert InvalidRequest can happen in the same cycle as an RxEqEval request"), and ends RxEqInProgress after it. The positive runs require `invalid>=1 second_eval>=1` in the PHY's register view (`regrules.rs` `n_invalid`, `n_second_eval`) and RxEqEval >= 3; fault 22 leaves out the second RxEqEval and is caught by `PIPE-REG-16` and nothing else. In L0 at 8.0 GT/s and above it sends a Standard SKP OS every 372 blocks (an EDS Data Block, then the SKP OS with the Data Parity and the
  LFSR of its scrambler: `PHY-SKP-02..04`; `run_blk.sh` holds L0 for 9000 PCLK and requires at least two, with faults 20 and 21 as the negatives); a Control SKP OS only at the start of the stream (16.0 GT/s and above).
  `run_blk.sh` runs `r1` .. `r4` (positive runs, one negative run per rule; a fault run counts only if its own rule id is reported).
  Flit Mode on the PIPE: PIPE Rev 7.1 (643108) does not define it. The word "flit" occurs 0 times in its text; its Table 3-1 gives 64 GT/s no Original-PIPE data width ("64 GT/s 4000 MHz N/A (20 bits)", "N/A (80 bits)"), the 64 GT/s and 128 GT/s rates exist on the SerDes architecture, where the MAC does the "8b/10b or 128b/130b or 1b/1b encode/decode" (architecture figure, p.18), and the EIOS bits of TxElecIdle for "the SerDes architecture in PCIe mode at 64 GT/s rate and 128 GT/s" count four symbols each; 128b/130b is carried as Data Blocks and Ordered Set blocks (`TxStartBlock`, `TxSyncHeader`; PIPE section 8.27 "128b/130b Encoding and Block Synchronization (PCIe 8, 16, and 32 GT/s)", p.156 of the contents) and a Flit Mode stream at 8.0 / 16.0 / 32.0 GT/s is exactly that (Data Blocks without tokens, SDS then Control SKP OS, SKP OS at fixed intervals, Base 4.2.3.4), so it needs no signal of its own. Where the PIPE defines nothing, nothing is modelled as a PIPE feature (no flit-aware PIPE rule exists to check); what is shown is that the words carry the stream: `crates/pcie-flit-bind/tests/flit_over_pipe.rs` runs two spec-mode nodes with Flit Mode negotiated at 8.0 / 16.0 / 32.0 GT/s through PIPE words (`pipeblk`, `PIPE-BLK-02a..d` silent, lane checkers silent, 24 TLPs each way intact). The SV MAC (`pipe_blkmac.sv`) does not negotiate Flit Mode (its TS / SDS / Control SKP order of 4.2.7.4.5 is not built); the 1b/1b flit stream of 64.0 GT/s is a SerDes-architecture matter and outside this Original-PIPE model.
