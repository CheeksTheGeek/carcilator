// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! SD memory card model: the SD bus mode (CMD line with CRC7, 1- and 4-bit DAT with CRC16) and the SPI mode, the card state machine,
//! initialisation, the registers, single and multiple block read and write, erase and write protect, a pin-level host driver, a
//! protocol checker and a small FAT image generator for end-to-end tests.
//!
//! Written from the SanDisk Secure Digital Card Product Manual rev. 1.9 (December 2003, "SD-PM": the layer 1.0 / 1.01 card). Everything
//! that manual does not define (high-capacity addressing, CMD8 / R7, CMD6 high speed, CMD23, bus idle levels, output delays chosen
//! inside the specified window, busy durations) is "defined here"; `docs/ref/sd/README.md` lists every such choice.

pub mod cmds;
pub mod crc;
pub mod regs;
pub mod rule;

pub use rule::Rule;
