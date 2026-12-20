//! Bakes Vinny's Google OAuth client into the loader for FakeNitro's Drive upload.
//!
//! The client is the JSON Google's Cloud Console downloads for a Desktop app client,
//! saved as `vinny-google-client.json` at the repo root. That file is gitignored (the repo
//! is public), so most builds don't have it: the loader then gets an empty file and the
//! Drive button says the build has no Google client. Nothing is read at launch.
//!
//! Watching a file that doesn't exist makes Cargo rebuild the loader on every build, so
//! while it is missing only `VINNY_GOOGLE_CLIENT_STAMP` is watched: `cargo xtask` sets it
//! from the file, so `cargo xtask install` picks the file up once it is added. A plain
//! `cargo build` after adding it needs `touch crates/loader/build.rs` once.

use std::path::Path;

fn main() {
    let client = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../vinny-google-client.json");
    println!("cargo:rerun-if-changed=build.rs");
    // Only one of the two is watched: a plain `cargo build` and `cargo xtask` then agree on
    // what they see, so switching between them rebuilds nothing.
    let text = match std::fs::read_to_string(&client) {
        Ok(text) => {
            println!("cargo:rerun-if-changed={}", client.display());
            text
        }
        Err(_) => {
            println!("cargo:rerun-if-env-changed=VINNY_GOOGLE_CLIENT_STAMP");
            String::new()
        }
    };
    let out = Path::new(&std::env::var("OUT_DIR").expect("cargo sets OUT_DIR")).join("google-client.json");
    // (Any rerun of this script recompiles the loader, so the inputs above are kept to two.)
    std::fs::write(&out, text).expect("OUT_DIR is writable");
}
