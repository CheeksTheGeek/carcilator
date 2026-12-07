<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. Data extracted from JEDEC JESD209-6 for internal use; the specification itself is not reproduced. -->

# LPDDR6 (JESD209-6) pins, sub-channels and addressing

Source: JESD209-6 §2.2-§2.4 (Tables 1-11, Figures 1-3). Citations are table numbers.

## Organisation
A die has **two independent sub-channels** (SC0 primary, SC1 secondary). Each sub-channel owns its CK, CS, CA[3:0], WCK, DQ[11:0] and RDQS pads
(Table 1 note 1); RESET_n, ZQ and ALERT are per die (ALERT is shared by the two sub-channels, 7.8.27.5.1.3). There is no DMI pin (Table 1 note 2):
data-bus inversion rides in the metadata bits of the data packet. Each sub-channel has 4 bank groups x 4 banks (Table 2). Normal mode ("x24") uses both
sub-channels; Static Efficiency mode (MR0 OP[2]=1) and Dynamic Efficiency mode (MR1 OP[6]=1, device switchable) use one sub-channel's 12 DQs at a time
and select the sub-channel with the SC operand of the command (Figures 1-3, Table 254 note 12). MR0 OP[3] tells which sub-channel a register file belongs to.

| Pin (per sub-channel) | Dir | Width | Function (Table 1) |
|---|---|---|---|
| CK_t, CK_c | in | 1 pair | command clock; CA sampled on both crossings, CS on the rising edge of CK_t |
| CS | in | 1 | chip select (single data rate); asynchronous in power-down |
| CA[3:0] | in | 4 | command/address, double data rate |
| WCK_t, WCK_c | in | 1 pair | write clock, 2x CK, captures write data and times read data |
| DQ[11:0] | inout | 12 | data, 24 beats per BL24 burst |
| RDQS_t, RDQS_c | out | 1 pair | read data strobe |
Per die: RESET_n (in, asynchronous), ALERT (out; open-drain high pulse, pulled low externally if unused), ZQ (240 ohm to VDDQ), VDD1, VDD2C, VDD2D, VDDQ, VSS.

## Addressing (Tables 2, 3)
Per sub-channel (normal mode, density = die/2) and per die in efficiency mode: 4 bank groups x 4 banks, 64 columns of 256-bit prefetch (C0-C5), page 2048 bytes, native burst length 24. Rows: 8192 (2 Gb sub-channel / 4 Gb die), 12288 (3/6), 16384 (4/8), 24576 (6/12), 32768 (8/16), 49152 (12/24), 65536 (16/32), 98304 (24/48), 131072 (32/64 Gb die). For non-binary densities the MSB-1 row bit must be low when the MSB is high (note 3).
A command carries the row on two commands (ACT-1: R16-R11, ACT-2: R10-R0), columns C5-C0 on WR/RD (C0 in F1 for the BL24 forms; BL48 forms fix C0 low), bank group BG[1:0] and bank BA[1:0].

## Speed grades (Table 4)
17 data rates 1067 .. 14400 Mbps (MR1 OP[4:0] = 0..16). CK is data rate / 4, WCK is CK x 2 ("WCK:CK ratio is 2:1 for all frequencies", 2.2). High rates (10667 and above) need the VDD2C/VDD2D DVFS settings of MR11/MR21; DVFSQ (VDDQ 0.3 V, unterminated) up to 3200 Mbps.

## Data packet (Tables 5-11)
A BL24 access on one 12-DQ sub-channel carries 256 payload bits D0-D255 plus 32 non-payload bits in 24 beats. The 32 bits are fixed-level (FIXL) fillers unless used by a metadata function: system meta M0-M15 (carve-out, 16 bits), DBI control I0-I15 (one per 16 payload bits, two bytes granularity), or link-protection check bits L0-L15 (the 16 check bits of the 272+16 SEC code covering D and M). DBI and link protection are exclusive; link protection covers system meta (Table 5). Payload mapping: beat b of DQ d carries four payload bits; beats 8-11 and 20-23 of DQ4, DQ5, DQ10, DQ11 are the metadata/filler slots (Table 6-11); the exact D-to-(DQ, beat) table is machine readable in crates/lpddr6/src/packet.rs (generated from the printed tables by tests).
