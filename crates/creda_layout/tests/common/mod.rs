//! A process for the tests, read from its files in `tests/data` as the
//! page reads it from the server.

#![allow(dead_code, reason = "each test file uses what it needs")]

use creda_layout::Tech;

pub const DATA: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/data/");

pub fn file(name: &str) -> String {
    std::fs::read_to_string(format!("{DATA}{name}"))
        .unwrap_or_else(|error| panic!("{name}: {error}"))
}

/// sky130A, its layers and stack read from open_pdks' files.
pub fn sky130() -> Tech {
    let mut tech = Tech::for_pdk("sky130A");
    tech.read_lyp(&file("sky130.lyp")).unwrap();
    tech.read_stack(&file("sky130A.stack")).unwrap();
    tech
}
