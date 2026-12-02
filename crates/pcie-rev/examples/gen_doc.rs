//! Writes docs/ref/pcie-versions.md from the data of the crate: `cargo run -p pcie-rev --example gen_doc > docs/ref/pcie-versions.md`.
fn main() {
    print!("{}", pcie_rev::doc::render());
}
