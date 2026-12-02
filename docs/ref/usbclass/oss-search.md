<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. -->
# Open-source USB device cores with a class function (search of 2026-12-02)

Goal: a second open-source USB device core that implements a class function (MSC, HID, UVC, UAC) on UTMI or ULPI, run under Carcilator with
the class host driver and checkers of this crate, next to `ultraembedded/core_usb_cdc` (CDC-ACM, already run).

Method: `gh search repos` (GitHub, read-only; keyword and language qualifiers: `utmi`, `ulpi`, `usb2`, `usb-device`, `usb`, `luna usb`,
`usb_cdc_core` for `verilog` and `systemverilog`) followed by `gh api` reads of the tree and README of every candidate that could be a device
core with a class (`/mnt/bulk/carc-scratch-models/oss-search/insp.sh`). Nothing was cloned except the core that is run; third-party code is never
committed (`tools/usbclass/oss_fetch.sh` clones to `/mnt/bulk/carc-scratch-models/oss/<name>` at a pinned commit, `build.sh` verifies the SHA and
never fetches). Build files were read before use: `yang151-bit/usb2.0-HS-uvc` has none (plain Verilog, no Makefile, no workflow).

## Candidates

| Repository (commit) | Interface | Class function | Verdict |
|---|---|---|---|
| `yang151-bit/usb2.0-HS-uvc` (22e231f4c12cecfe6bb2eb7ceef94a148070ee06; the headers of the files say LGPL 2.1, the repository has no licence file) | UTMI, high speed | **UVC** camera (YUY2, isochronous IN, own 12-byte payload header) | **run**: `oss_uvc` in `tools/usbclass/run_all.sh` (below) |
| `WangXuan95/FPGA-USB-Device` (ebf0696f0b1dc604a4ed8eedee4c3eae1643e66f, LGPL 2.1) | raw D+ / D- (three FPGA pins), full speed only, no UTMI / ULPI | **MSC** (`usb_disk_top`), **HID** keyboard, **UAC**, **UVC**, CDC | not run: it has no UTMI or ULPI side. It is the best candidate for MSC / HID / UAC; running it needs a UTMI to D+ / D- adapter (NRZI, bit stuffing, SYNC / EOP on the line, a 48 MHz sampling clock), which is a PHY model this repository does not have |
| `ultraembedded/core_usb_cdc`, `core_usb_uart` | UTMI | CDC-ACM | `core_usb_cdc` is run since the previous pass; `core_usb_uart` is the same SIE and the same class |
| `ulixxe/usb_cdc`, `no2fpga/no2muacm`, `avakar/usbcorev`, `esynr3z/usb20dev` | raw D+ / D-, full speed | CDC-ACM, or no protocol engine (`usb20dev`: "Protocol Engine: not implemented yet") | not run |
| `Zeba-Xie/Open-USB2.0-Device-Controller` (no licence file), `www-asics-ws/usb2_dev` (OpenCores `usb2_dev`, UTMI + Wishbone) | ULPI + AHB / ICB; UTMI + Wishbone | none: generic endpoint controllers, the class function is software | not run: no class function |
| `ObKo/USBCore` (VHDL, MIT), `mcjtag/axis_usbd` (MIT) | ULPI, high speed | vendor-specific bulk bridge (flasher, loopback, AXI-Stream), no standard class | not run |
| LUNA (`greatscottgadgets/luna`), `gregdavill/luna-usb-serial-acm`, `jevinskie/liteluna` | Amaranth / LiteX generators (ULPI), Verilog only after running the generator | CDC-ACM, MIDI | not run: the classes available are CDC-ACM (already covered) and USB-MIDI (not a class this crate checks) |

No open-source **MSC, HID or UAC** core on UTMI or ULPI was found. The MSC / HID / UAC functions that exist as open-source RTL are in
`WangXuan95/FPGA-USB-Device` and sit behind a bit-level full-speed front end.

## Running `yang151-bit/usb2.0-HS-uvc`

`usb_uvc_core.v` (UTMI side, `inport_*` payload byte stream, `frame_i` / `pts_i` for the header) with its SIE (`usbf_*.v`, derived from `core_usb_cdc`)
and descriptor ROM (`usb_descriptor_video.v`). The repository's own top (`usb_uvc_top.v`, `top.v`, `usb_wrapper.v`, `frame.v`) uses Gowin vendor IP
(PLL, `fifo_sc_top`) and is **not** compiled (owner rule: no vendor simulation models); `rtl/usbclass_ref/tb_oss_uvc.sv` replaces the FIFO and the
frame generator by a 480 x 361 YUY2 byte stream of the pattern the UVC driver checks, latched per payload like the original top does.
`usb_descriptor_video.v` selects bytes of a macro with ``{`WIDTH}[7:0]`` (a bit-select of a concatenation of an unsized constant: IEEE 1800-2023 11.4.12
forbids unsized constants in concatenations, the Carcilator front end reports an error); `tools/usbclass/patch_uvc_desc.py` writes a rewritten copy
(`(`WIDTH) >> 8` with a size cast) to the output directory, the clone is untouched. The session is the streaming variant (`+UC_FLAGS=8`: one poll per
microframe, frames of 343 payloads).

Result (`tools/usbclass/run_all.sh oss_uvc`, expected set `UTMI-U1 UVC-6 UVC-7`):

* enumeration at high speed, descriptors, configuration, SET_INTERFACE work; the core streams: the first frame of 346,560 bytes arrives intact
  (every pixel is the pattern, the payload headers are accepted by UVC-8 / UVC-10);
* the core answers every class request but GET_CUR of the probe control with a zero-length packet (it ACKs unknown class requests): GET_LEN returns
  no data (UVC 1.1 4.3.1.1 requires it, rule UVC-6) and the commit that follows carries the nothing it got (UVC-7, a host rule: the driver commits what
  the device returned);
* GET_CUR of the probe control reaches the core's handler (`UVC_GET_CONFIGURATION` in its `$display`) and is answered with a zero-length packet, not
  the 34 bytes of its ROM, with the IN token 100 bit times behind the SETUP handshake (the high-speed host gap of this model, USB 2.0 7.1.18.2); this is
  reproduced with the host IN token as early as the model sends it, so it is reported as the core's, not diagnosed further (rule UVC-6);
* the core changes DataIn while TXReady is low (UTMI-U1, 13 occurrences);
* the second frame has wrong pixels: **the core's defect, not the testbench's** (diagnosed 2026-12-02; `+HDRTRACE` of `tb_oss_uvc.sv` prints every cycle
  after a TXReady stall with the core's byte counter). The core builds the 12-byte payload header from a flag `pkt_head` that the SOF sets and
  `if (inport_cnt_q == HERADER_LEN-1) pkt_head <= 0` clears **without waiting for the SIE to accept byte 11**. When the PHY holds TXReady low
  in exactly the cycle in which header byte 11 (`{5'd0, sofCounts[10:8]}`, the high byte of the SCR) is presented, `pkt_head` falls anyway: DataIn
  switches from 0x00 to the first pixel of the payload while TXReady is low (UTMI-U1), the host receives that pixel as header byte 11 and the
  pixel stream of that payload starts one byte late. 7 of the 686 payloads of the run (payloads 50 .. 53 and 55 .. 57 of frame 1) were hit; the
  receiver sees 4044 + 3033 = 7077 wrong bytes in two runs, every byte of every hit payload off by one pixel (got = want + 3) and the frame still
  has its 346,560 bytes (the length of a payload is fixed by `inport_len_i`), so no size rule sees it. The testbench stream source is not involved: with `HDRTRACE` the pixel
  at `rd = 0` is on DataIn while the core has `cnt = 11`, `pkt_head = 0`, TXReady = 1 only after the stalled cycle, in all 7 occurrences, and
  frame 0 had no stall at that byte. The six other UTMI-U1 reports (`DataIn 48 -> 49`, `00 -> 01`, `25 -> 26`, `8c -> 8d`, `f2 -> f3`, `dd -> de`)
  are the same design flaw without data loss: the PTS / SCR header bytes are taken combinationally from the free-running `pts_i` counter
  (cnt 3 and 7, the second byte of the PTS), which carries into the next byte while the SIE is stalled. A PHY may hold TXReady low at any
  byte (UTMI 1.05 4.4), so a camera built on this core is exposed to both whenever its PHY stalls.
  Rule: the pixel that replaced header byte 11 breaks UVC 1.1 2.4.3.3, "The most-significant 5 bits (D47..D43) are reserved, and must be
  set to zero" of the SCR (the replaced byte is the last one of the SCR): rule **UVC-11** (new, `UvcScr`) reports it in each of the 7 payloads; the
  host driver's pixel comparison now names the first wrong byte and the runs (`first at byte 50550: got 0x76, want 0x73`). Expected set of the run:
  `UTMI-U1 UVC-11 UVC-6 UVC-7`.
