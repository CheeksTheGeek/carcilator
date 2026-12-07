// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! `scemi-sites <crates/scemi/src>`: the mutation sites of the checkers, one `skip:<file>:<line>` per line (see `mutation::sites`).

fn main() {
    let dir = std::env::args().nth(1).unwrap_or_else(|| "crates/scemi/src".to_string());
    for s in scemi::mutation::sites(std::path::Path::new(&dir), "crates/scemi/src/") {
        println!("{s}");
    }
}
