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
| `WangXuan95/FPGA-USB-Device` (ebf0696f0b1dc604a4ed8eedee4c3eae1643e66f, LGPL 2.1) | raw D+ / D- (three FPGA pins), full speed only, no UTMI / ULPI | **MSC** (`usb_disk_top`), **HID** keyboard, **UAC**, **UVC**, CDC (one and two ports) | **run** (second pass, below): the pin-level host `usb::pins` drives the pins, no UTMI adapter is involved |
| `ultraembedded/core_usb_cdc`, `core_usb_uart` | UTMI | CDC-ACM | `core_usb_cdc` is run since the previous pass; `core_usb_uart` is the same SIE and the same class |
| `ulixxe/usb_cdc`, `no2fpga/no2muacm`, `avakar/usbcorev`, `esynr3z/usb20dev` | raw D+ / D-, full speed | CDC-ACM, or no protocol engine (`usb20dev`: "Protocol Engine: not implemented yet") | not run |
| `Zeba-Xie/Open-USB2.0-Device-Controller` (no licence file), `www-asics-ws/usb2_dev` (OpenCores `usb2_dev`, UTMI + Wishbone) | ULPI + AHB / ICB; UTMI + Wishbone | none: generic endpoint controllers, the class function is software | not run: no class function |
| `ObKo/USBCore` (VHDL, MIT), `mcjtag/axis_usbd` (MIT) | ULPI, high speed | vendor-specific bulk bridge (flasher, loopback, AXI-Stream), no standard class | not run |
| LUNA (`greatscottgadgets/luna`), `gregdavill/luna-usb-serial-acm`, `jevinskie/liteluna` | Amaranth / LiteX generators (ULPI), Verilog only after running the generator | CDC-ACM, MIDI | not run: the classes available are CDC-ACM (already covered) and USB-MIDI (not a class this crate checks) |

No open-source **MSC, HID or UAC** core on UTMI or ULPI was found. The MSC / HID / UAC functions that exist as open-source RTL are in
`WangXuan95/FPGA-USB-Device` and sit behind a bit-level full-speed front end; the second pass runs them on their pins.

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
  has its 346,560 bytes (the length of a payload is fixed by `inport_len_i`), so no size rule sees it. Comparison with the stream source: the source's frame 1 and the received payloads agree byte for byte except in those 7 payloads (the host driver prints the runs of wrong bytes: `(50550, 4044, 3), (55605, 3033, 3)`); FID toggles at the frame boundary and EOF is set on the last payload only (UVC-9 clean), both come from the testbench's `frame_i` input, which the core copies into header byte 1. The testbench stream source is not involved: with `HDRTRACE` the pixel
  at `rd = 0` is on DataIn while the core has `cnt = 11`, `pkt_head = 0`, TXReady = 1 only after the stalled cycle, in all 7 occurrences, and
  frame 0 had no stall at that byte. The six other UTMI-U1 reports (`DataIn 48 -> 49`, `00 -> 01`, `25 -> 26`, `8c -> 8d`, `f2 -> f3`, `dd -> de`)
  are the same design flaw without data loss: the PTS / SCR header bytes are taken combinationally from the free-running `pts_i` counter
  (cnt 3 and 7, the second byte of the PTS), which carries into the next byte while the SIE is stalled. A PHY may hold TXReady low at any
  byte (UTMI 1.05 4.4), so a camera built on this core is exposed to both whenever its PHY stalls.
  Rule: the pixel that replaced header byte 11 breaks UVC 1.1 2.4.3.3, "The most-significant 5 bits (D47..D43) are reserved, and must be
  set to zero" of the SCR (the replaced byte is the last one of the SCR): rule **UVC-11** (new, `UvcScr`) reports it in each of the 7 payloads; the
  host driver's pixel comparison now names the first wrong byte and the runs (`first at byte 50550: got 0x76, want 0x73`). Expected set of the run:
  `UTMI-U1 UVC-11 UVC-6 UVC-7`.

## Running `WangXuan95/FPGA-USB-Device` on its D+ / D- pins (second pass)

Pinned commit `ebf0696f0b1dc604a4ed8eedee4c3eae1643e66f` (`tools/usbclass/oss_fetch.sh`; `build.sh` verifies the SHA and never fetches). **Inspected before use**: the repository has
no build script of any kind (no Makefile, no workflow, no `.core`, no tcl; only `README.md`, `LICENSE`, `figures/` and `RTL/`); nothing of it is run, only
`RTL/usbfs_core/*.v` and `RTL/usb_class/*.v` are compiled (the `fpga_examples` tops use the Altera `altpll` primitive and a 24 KiB initial image; the testbench
`rtl/usbclass_ref/tb_oss_fs.sv` replaces them with the user side of each function).

How: `usb::pins::PinBench` (crates/usb) is the host model on the three pins: a 60 MHz clock (the core's), five clocks per full-speed bit, the host's packets encoded to NRZI / bit stuffed edges by
`usb::line::encode` and driven as `oe / dp / dn`, the device's packets rebuilt from the sampled pins by `PacketDecoder`; the host program is the one that runs over UTMI (enumeration, the
class driver of the CLASS parameter wrapped in the class checker); the USB 2.0 checker sees every edge of both sides. The testbench resolves the nets (strong drivers: host `oe`, the core's
tri-state outputs; weak: the pull-up on D+ switched by `usb_dp_pull` and the pull-downs of the host). The unit test `crates/usb/tests/pins.rs` runs the bench against a pin-level device built
from `usb::line::encode`: the host's packets decode to the bytes sent, the device answer arrives, SE1 / unknown levels are counted.

Two things are not the core's: the host debounces a connect for 5 ms instead of 100 ms (the 100 ms of USB 2.0 7.1.7.3 would be 35 s of every run at 170 k clocks per second), and one copy of
`usbfs_core_top.v` (output directory, `tools/usbclass/patch_fs_core.py`) has the power-on hold `RESET_CYCLES = 120000000` (2 s at 60 MHz: the core keeps D+ released and the device in reset
for 2 s after `rstn`) shortened to 60000 clocks. The unpatched serial core did not get past the hold in 15 minutes (900 s timeout) of Carcilator time.

Results (`tools/usbclass/run_all.sh oss_fs_serial oss_fs_serial2 oss_fs_camera oss_fs_disk oss_fs_keyboard oss_fs_audio`; the data path of every function is verified by its session even where rules are reported):

| Function | Session | Data path | Rules reported (each with its cause) |
|---|---|---|---|
| serial (CDC-ACM) | `+UC_FLAGS=1` (no line coding) | 464 bytes looped back | `CDC-1` |
| serial, line coding requests | default | | adds `ACM-4` |
| serial2 (two ACM) | `+UC_FLAGS=1` first port, `+UC_FLAGS=33` second port (`F_SECOND`) | 464 bytes looped back on each | `CDC-1` (twice: both functions) |
| camera (UVC) | `+UC_FLAGS=8` | 2 frames of 320 x 240 YUY2 (153,600 bytes), every pixel the pattern | `UVC-2`, `UVC-4`, `UVC-6` |
| disk (MSC) | `+UC_FLAGS=6` (no BOT cases, no 16-byte commands) | 9 blocks written and read back | `MSC-4` |
| disk, BOT cases | `+UC_FLAGS=4` | | adds `BOT-10` and the session ends at case 2 ("no CSW") |
| keyboard (HID) | `+UC_FLAGS=64` (generic HID session) | 4 reports, 2 of them non-zero | none (clean) |
| audio (UAC1) | default (speaker, OUT) and `+UC_FLAGS=128` (microphone, IN) | 24 packets each way (4608 bytes) | none (clean) |

* **`bcdUSB` 0x0110, every function: not reported (corrected 2026-12-02)**. The core is a USB 1.1 device (full speed only). An earlier `USB-D6` flagged 0110H on every function from the errata of
  2002-05-28 ("Any peripheral designed to the USB 2.0 specification should use 0200 as the bcdUSB value"); which specification a full-speed device was designed to is not observable, 9.6.1 asks
  0200H of a "high-speed capable device", and the USB CV (TD 9.1, assertions 1.2.3 / 1.2.4) accepts a major byte of 01H with a minor byte of 00H, 01H or 10H. `USB-D6` now flags a value that is not BCD,
  a 1.x value on a high-speed device, a device below 2.0 that answers device_qualifier / other_speed_configuration, and a BOS descriptor on a device below 0201H; the six functions report none of these.
* **`CDC-1`** (both CDC functions): the first class-specific descriptor of the communications interface is the Abstract Control Management descriptor (`04 24 02 00`); CDC 1.2 5.2.3 requires
  the class-specific descriptor to "start with a header" (CDC 1.2 5.2.3.1, Header Functional Descriptor "marks the beginning of the concatenated set of functional descriptors", 5.2.3); the descriptors have a Union descriptor too but no Header and no Call Management.
* **`ACM-4`** (serial): GET_LINE_CODING answers seven zero bytes (a bit rate of 0 and 0 data bits) although the ACM descriptor announces no line coding request (bmCapabilities 0): the
  core's control endpoint answers every class IN request with data (`ep00_resp` is 0 outside the camera's probe), so a request the device does not support is answered with zeros and no STALL.
* **`UVC-2`, `UVC-4`, `UVC-6`** (camera): the Input Terminal descriptor of the camera is 10 bytes (a Camera Terminal is 15 + n, an Input Terminal 8: UVC 1.1 3.7.2.2); `dwMaxVideoFrameBufferSize` is
  65536 for a 153,600 byte frame (UVC 1.1 Uncompressed 1.1 Table 3-2); the core answers GET_LEN of the probe control with the first two bytes of the probe structure (`ep00_resp` returns the
  probe for every class IN request of that control: `usb_camera_top.v` compares wValue and wIndex, not bRequest) instead of the length 34 (UVC 1.1 4.3.1.1). SET_CUR of the probe is not stored
  (the camera streams one format and one frame). A driver that proposes the frame interval 333,333 would be corrected by the device; the session now proposes the first interval of the
  frame descriptor (the camera's 1,920,000 = 192 ms), which the previous rule `UVC-6` (SET_CUR probe: dwFrameInterval is not one of the descriptor's) had reported as the *host's* defect.
  The camera drives `vf_byte` into its output register every clock until the next request: the testbench's pixel source holds the byte of a request until the next one (a combinational source
  shifts every pixel by one: not a core defect).
* **`MSC-4`** (disk): no serial number string (`iSerialNumber` 0, MSC compliance 5.1.1: a Bulk-Only device shall have one of at least 12 characters).
* **`BOT-10`** (disk, BOT cases): in case 2 of Bulk-Only Transport 6.7 (the host expects less data than the device has: `Hn < Di`, BOT 6.7.2: the device halts Bulk-In after Hn bytes and sends the CSW once the host cleared the halt) the host's read of the status stage returns 36 bytes (the INQUIRY data length) whose first four bytes (0x1008000) are not the CSW signature: the core keeps sending data instead of halting; the session then finds no CSW ("case 2: no CSW"). The cause: the core has no STALL handshake at all (`usbfs_transaction.v`: `//localparam [3:0] PID_STALL = 4'hE; // unused in this USB 1.1 device core`), so it can neither halt Bulk-In (BOT 6.7) nor refuse a class request it does not know (that is also why the serial function ACKs SET_HOOK_STATE: `CDC-6`).
* **keyboard**: the report descriptor, boot interface and reports are clean under the HID checker (HID-1 .. HID-12): 4 reports, each held to the parsed report descriptor.
* **audio**: the two AudioStreaming interfaces (microphone IN 0x82 and speaker OUT 0x01, one interface each) are clean under the UAC checkers (a checker per streaming interface now).
  The session picks the interface by direction (`+UC_FLAGS=128`: capture); the previous session drove the first AudioStreaming interface, an IN endpoint, as if it were OUT.
