// SPDX-License-Identifier: GPL-3.0-or-later
//! `b2b <scenario> [options]`: see [`pcievhost_scenarios::b2b::run`].

fn main() {
    pcievhost_scenarios::b2b::run(std::env::args().skip(1).collect(), None);
}
