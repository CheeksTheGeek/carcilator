// Generated from usb::eusb2_rsm::TABLE by crates/usb/tests/eusb2x.rs (USB_WRITE_CATALOGUE=1). Do not edit.
// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
function automatic logic [4:0] rsm_next(input logic [4:0] st, input logic [5:0] ev);
  rsm_next = st;
  if (ev == 6'd0) rsm_next = 5'd0;
  else begin
    case ({st, ev})
      {5'd0, 6'd1}: rsm_next = 5'd1; // Default CfgHost -> HConnDetect: 5.2.2: Host repeater configuration acknowledged, Host mode, Connect.Detect (5.3.1)
      {5'd0, 6'd2}: rsm_next = 5'd16; // Default CfgPeriph -> PConnAnnounce: 5.2.2: Peripheral repeater configuration acknowledged, Peripheral mode, Connect.Announce (5.4.1)
      {5'd1, 6'd11}: rsm_next = 5'd2; // HConnDetect PullUp -> HConnAnnounce: 5.3.1.1 Exit from Connect.Detect: D+ or D- pull-up detected
      {5'd1, 6'd4}: rsm_next = 5'd10; // HConnDetect CmTest -> HL0Idle: 5.3.1.1 Exit from Connect.Detect: CM.Test received, L0 with HS termination for the compliance test
      {5'd2, 6'd5}: rsm_next = 5'd3; // HConnAnnounce CmReset -> HCmReset: 5.3.1.2 Exit from Connect.Announce: CM.Reset detected
      {5'd3, 6'd14}: rsm_next = 5'd4; // HCmReset Se0Seen -> HResetSe0: 5.3.2 Exit from CM.Reset: eSE0 at eD+/eD- after CM.Reset
      {5'd4, 6'd15}: rsm_next = 5'd5; // HResetSe0 DevChirp -> HChirpDev: 5.3.3.1 Exit from Reset.SE0: device chirp detected at UDSP
      {5'd4, 6'd19}: rsm_next = 5'd9; // HResetSe0 EorFsLs -> HResetEor: 5.3.3.1 Exit from Reset.SE0: FS (LS) operation and logic 1 at eD+ (eD-)
      {5'd5, 6'd16}: rsm_next = 5'd6; // HChirpDev DevChirpEnd -> HChirpWait: 5.3.3.2 Figure 5-7: device chirp ended
      {5'd6, 6'd17}: rsm_next = 5'd7; // HChirpWait HostChirp -> HChirpHost: 5.3.3.2 Figure 5-7: host chirp started
      {5'd6, 6'd19}: rsm_next = 5'd9; // HChirpWait EorFsLs -> HResetEor: 5.3.3.2 Exit from Reset.Chirp: the start of FS / LS EOReset
      {5'd7, 6'd18}: rsm_next = 5'd8; // HChirpHost ChirpDone -> HChirpEnd: 5.3.3.2 Figure 5-7: end of the K-J chirp forwarding
      {5'd8, 6'd20}: rsm_next = 5'd9; // HChirpEnd EorHs -> HResetEor: 5.3.3.2 Exit from Reset.Chirp: after the K-J chirps and HS EOReset detected
      {5'd9, 6'd21}: rsm_next = 5'd10; // HResetEor EorDone -> HL0Idle: 5.3.3.3 Exit from Reset.EOR: L0 upon completing the EOReset
      {5'd10, 6'd22}: rsm_next = 5'd12; // HL0Idle PktEusb -> HL0Tx: 5.3.4.1 Exit from L0.Idle: un-squelched / idle J to K at eUSPh
      {5'd10, 6'd23}: rsm_next = 5'd11; // HL0Idle PktUsb2 -> HL0Rx: 5.3.4.1 Exit from L0.Idle: un-squelched / idle J to K / SE0 at D+/D-
      {5'd10, 6'd7}: rsm_next = 5'd13; // HL0Idle CmL1 -> HLxIdle: 5.3.4.1 Exit from L0.Idle: CM.L1 (CM.FS) to Lx.Idle
      {5'd10, 6'd8}: rsm_next = 5'd13; // HL0Idle CmL2 -> HLxIdle: 5.3.4.1 Exit from L0.Idle: CM.L2 to Lx.Idle
      {5'd10, 6'd9}: rsm_next = 5'd14; // HL0Idle SoResume -> HLxResume: 5.3.4.1 Exit from L0.Idle: SOResume to Lx.Resume
      {5'd10, 6'd25}: rsm_next = 5'd13; // HL0Idle JAfterCmFs -> HLxIdle: 5.3.4.1 Exit from L0.Idle: in HS, J at UDSP after CM.FS and TSTROBE sent, to Lx
      {5'd10, 6'd5}: rsm_next = 5'd3; // HL0Idle CmReset -> HCmReset: 5.3.4.1 Exit from L0.Idle: CM.Reset received, to Reset (CM.Reset)
      {5'd11, 6'd24}: rsm_next = 5'd10; // HL0Rx PktEnd -> HL0Idle: 5.3.4.2 Exit from L0.Rx: packet forwarded, idle
      {5'd11, 6'd26}: rsm_next = 5'd15; // HL0Rx WakeTimer -> HLxWake: 5.3.4.2 Exit from L0.Rx: FS/LS wake timer expires, Lx.Wake
      {5'd12, 6'd24}: rsm_next = 5'd10; // HL0Tx PktEnd -> HL0Idle: 5.3.4.3 Exit from L0.Tx: transmission completed, squelch / EOP
      {5'd12, 6'd28}: rsm_next = 5'd0; // HL0Tx DiscAnn -> Default: 5.3.4.3 Exit from L0.Tx: HS device disconnect announcement sent, Default
      {5'd13, 6'd9}: rsm_next = 5'd14; // HLxIdle SoResume -> HLxResume: 5.3.5.1 Exit from Lx.Idle: Resume detected at eUSPh
      {5'd13, 6'd29}: rsm_next = 5'd15; // HLxIdle RemoteWakeUsb2 -> HLxWake: 5.3.5.1 Exit from Lx.Idle: Remote Wake detected at UDSP
      {5'd13, 6'd5}: rsm_next = 5'd3; // HLxIdle CmReset -> HCmReset: 5.3.5.1 Exit from Lx.Idle: CM.Reset received, Reset
      {5'd14, 6'd32}: rsm_next = 5'd10; // HLxResume EoResume -> HL0Idle: 5.3.5.2 Exit from Lx.Resume: EOResume at eUSPh and Resume completed at UDSP
      {5'd15, 6'd9}: rsm_next = 5'd14; // HLxWake SoResume -> HLxResume: 5.3.5.3 Exit from Lx.Wake: SOResume at eUSPh
      {5'd15, 6'd34}: rsm_next = 5'd13; // HLxWake WakeDoneIdle -> HLxIdle: 5.3.5.3 Exit from Lx.Wake: TSE0_FILTER timeout and idle J, Lx.Idle
      {5'd16, 6'd12}: rsm_next = 5'd17; // PConnAnnounce Ed1Announce -> PConnAck: 5.4.1.1 Exit from Connect.Announce: logic 1 at eD+ (eD-), FS (LS) transceiver and pull-up enabled
      {5'd17, 6'd13}: rsm_next = 5'd18; // PConnAck AckDone -> PHostReset: 5.4.1.2 Exit from Connect.Acknowledge: the connect acknowledgement completed
      {5'd18, 6'd14}: rsm_next = 5'd19; // PHostReset Se0Seen -> PResetSe0: 5.4.2.2 Exit from Host Reset: SE0 detected at UUSP
      {5'd19, 6'd15}: rsm_next = 5'd20; // PResetSe0 DevChirp -> PChirpDev: 5.4.3.1 Exit from Reset.SE0: device chirp detected at eDSPp
      {5'd19, 6'd19}: rsm_next = 5'd24; // PResetSe0 EorFsLs -> PResetEor: 5.4.3.1 Exit from Reset.SE0: data J detected at UUSP (FS / LS EOReset)
      {5'd20, 6'd16}: rsm_next = 5'd21; // PChirpDev DevChirpEnd -> PChirpWait: 5.4.3.2 Figure 5-13: device chirp ended
      {5'd21, 6'd17}: rsm_next = 5'd22; // PChirpWait HostChirp -> PChirpHost: 5.4.3.2 Figure 5-13: K-J chirps detected
      {5'd21, 6'd19}: rsm_next = 5'd24; // PChirpWait EorFsLs -> PResetEor: 5.4.3.2 Exit from Reset.Chirp: FS J at UUSP after SE0 without host K-J chirps
      {5'd22, 6'd18}: rsm_next = 5'd23; // PChirpHost ChirpDone -> PChirpEnd: 5.4.3.2 Figure 5-13: end of the K-J chirp forwarding
      {5'd23, 6'd14}: rsm_next = 5'd24; // PChirpEnd Se0Seen -> PResetEor: 5.4.3.2 Exit from Reset.Chirp: SE0 after host K-J chirps at UUSP
      {5'd24, 6'd21}: rsm_next = 5'd25; // PResetEor EorDone -> PL0Idle: 5.4.3.3 Exit from Reset.EOR: L0 upon completing the EOReset
      {5'd25, 6'd22}: rsm_next = 5'd26; // PL0Idle PktEusb -> PL0Rx: 5.4.4.1 Exit from L0.Idle: un-squelched / data K at eDSPp, L0.Rx
      {5'd25, 6'd23}: rsm_next = 5'd27; // PL0Idle PktUsb2 -> PL0Tx: 5.4.4.1 Exit from L0.Idle: un-squelched / data K / host Resume K at UUSP, L0.Tx
      {5'd25, 6'd7}: rsm_next = 5'd28; // PL0Idle CmL1 -> PLxIdle: 5.4.4.1 Exit from L0.Idle: CM.L1 (CM.FS) in an FS/LS link, Lx
      {5'd25, 6'd8}: rsm_next = 5'd28; // PL0Idle CmL2 -> PLxIdle: 5.4.4.1 Exit from L0.Idle: CM.L2, Lx
      {5'd25, 6'd10}: rsm_next = 5'd30; // PL0Idle SoWake -> PLxWake: 5.4.4.1 Exit from L0.Idle: SOWake at eDSPp, Lx.Wake
      {5'd25, 6'd25}: rsm_next = 5'd28; // PL0Idle JAfterCmFs -> PLxIdle: 5.4.4.1 Exit from L0.Idle: HS link, CM.FS, idle J at UUSP before the timer expires and TSTROBE sent, Lx
      {5'd25, 6'd35}: rsm_next = 5'd19; // PL0Idle CmFsTimeout -> PResetSe0: 5.4.4.1 Exit from L0.Idle: CM.FS and SE0 at UUSP unchanged at the TPR_RESET_FROM_HS expiration, Reset
      {5'd25, 6'd15}: rsm_next = 5'd19; // PL0Idle DevChirp -> PResetSe0: 5.4.4.1 Exit from L0.Idle: device chirp K at eDSPp after switching to FS, Reset
      {5'd25, 6'd14}: rsm_next = 5'd19; // PL0Idle Se0Seen -> PResetSe0: 5.4.4.1 Exit from L0.Idle: FS operation, SE0 at UUSP, Reset
      {5'd26, 6'd24}: rsm_next = 5'd25; // PL0Rx PktEnd -> PL0Idle: 5.4.4.3 Exit from L0.Rx: packet transmitted at D+/D-, squelch / EOP at eD+/eD-
      {5'd26, 6'd28}: rsm_next = 5'd0; // PL0Rx DiscAnn -> Default: 5.4.4 Figure 5-14: device disconnect / USP port reset announcement, Default
      {5'd27, 6'd24}: rsm_next = 5'd25; // PL0Tx PktEnd -> PL0Idle: 5.4.4.2 Exit from L0.Tx: squelch or EOP followed by idle J, forwarding completed
      {5'd27, 6'd14}: rsm_next = 5'd19; // PL0Tx Se0Seen -> PResetSe0: 5.4.4.2 Exit from L0.Tx: SE0 beyond the LS keep-alive duration or the link is FS, Reset
      {5'd27, 6'd27}: rsm_next = 5'd29; // PL0Tx ResumeTimer -> PLxResume: 5.4.4.2 Exit from L0.Tx: the Resume timer expires, Lx.Resume
      {5'd28, 6'd31}: rsm_next = 5'd29; // PLxIdle ResumeUsb2 -> PLxResume: 5.4.5.1 Exit from Lx.Idle: Resume detected at UUSP
      {5'd28, 6'd30}: rsm_next = 5'd30; // PLxIdle WakeEusb -> PLxWake: 5.4.5.1 Exit from Lx.Idle: Remote Wake detected at eDSPp
      {5'd28, 6'd14}: rsm_next = 5'd19; // PLxIdle Se0Seen -> PResetSe0: 5.4.5.1 Exit from Lx.Idle: SE0 detected at UUSP, Reset
      {5'd29, 6'd32}: rsm_next = 5'd25; // PLxResume EoResume -> PL0Idle: 5.4.5.2 Exit from Lx.Resume: EOResume at UUSP, L0.Idle
      {5'd30, 6'd33}: rsm_next = 5'd29; // PLxWake WakeDoneResume -> PLxResume: 5.4.5.3 Figure 5-15: wake completion with host Resume, Lx.Resume
      {5'd30, 6'd34}: rsm_next = 5'd28; // PLxWake WakeDoneIdle -> PLxIdle: 5.4.5.3 Figure 5-15: wake completion without host Resume, Lx.Idle
      default: ;
    endcase
  end
endfunction
