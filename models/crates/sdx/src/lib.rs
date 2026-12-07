// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! SD full specification set: models, checkers and host programs beyond the SD Physical Layer 1.01 card of `periph::sd`.
//!
//! * Physical Layer 9.10 deltas: SDUC (CMD22, 38-bit addressing), extension registers (CMD48 / CMD49), command queue (CMD43 .. CMD47),
//!   cache and performance enhancement ([`phys`], [`chk`], [`rules`]); revisions in [`rev`].
//! * SDIO 3.00 ([`sdio`]), UHS-II link ([`uhs2`]), SD Host Controller ([`sdhci`]).
//!
//! The base SD bus rules (framing, CRC, NCR / NAC, tISU) stay with `periph::sd::Checker`; the engines ([`eng`]) and the decoder ([`dec`])
//! here are the shared pin-level layer of the new models. Everything the specifications leave open is "defined here":
//! `docs/ref/sdx/README.md`.

pub mod chk;
pub mod cis;
pub mod dec;
pub mod eng;
pub mod fault;
pub mod link;
pub mod mutation;
pub mod phys;
pub mod reg;
pub mod rules;
pub mod rev;
pub mod scen;
pub mod seed;
pub mod sdhci;
pub mod uhs2;
pub mod uhs2_chk;
pub mod uhs2_tab;
pub mod sdio;
pub mod sdio_chk;
pub mod sdio_scen;
pub mod sdio_spi;
pub mod spi_bit;
pub mod sx;
pub mod wire;

pub use rules::Rule;
