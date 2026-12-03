// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Channel 0 bit 3 of a data island is 0 on the first character of a packet and 1 on the other 31 (HDMI 1.4 Figure 5-3, row D3 of TMDS channel 0: guard band 1, packet
//! start 0, packet 1, trailing guard band 1). The link tests build their stream with the same function the checker is tuned to, so only a test that states the polarity
//! outright can catch an inversion; it was recorded the wrong way round until the open source transmitter hdl-util/hdmi disagreed (docs/ref/oss-hdmi-util.md).
use hdmi::packet::Packet;

#[test]
fn bit3_of_channel_0_is_low_on_the_first_character_only() {
    for p in [Packet::null(), Packet::from_body([0x82, 0x02, 0x0d], &[0x5a; 13])] {
        let n = p.nibbles();
        assert_eq!(n[0][0] & 8, 0, "first character of the packet");
        for (k, c) in n.iter().enumerate().skip(1) {
            assert_eq!(c[0] & 8, 8, "character {k}");
        }
    }
}
