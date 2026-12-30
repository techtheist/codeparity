//! Invalidate locally cached results when analysis code changes, including dev builds.
use sha2::{Digest, Sha256};
use std::{fs, path::Path};
pub fn track(path: &Path, scan: &mut Sha256, review: &mut Sha256) {
    if path.is_dir() {
        let mut children = fs::read_dir(path)
            .unwrap()
            .map(|entry| entry.unwrap().path())
            .collect::<Vec<_>>();
        children.sort();
        for p in children {
            track(&p, scan, review);
        }
    } else if path.extension().is_some_and(|s| s == "rs")
        || path.ends_with("Cargo.lock")
        || path.ends_with("review.txt")
    {
        let data = fs::read(path).unwrap();
        scan.update(Sha256::digest(&data));
        if path.starts_with("src/inference")
            || path.starts_with("src/scenarios/python")
            || path.ends_with("inference.rs")
            || path.ends_with("Cargo.lock")
        {
            review.update(Sha256::digest(&data));
        }
    }
}
#[cfg(not(test))]
fn main() {
    let (mut scan, mut review) = (Sha256::new(), Sha256::new());
    for input in ["src", "Cargo.lock"] {
        println!("cargo:rerun-if-changed={input}");
        track(Path::new(input), &mut scan, &mut review);
    }
    println!("cargo:rustc-env=SCAN_ID={:x}", scan.finalize());
    println!("cargo:rustc-env=REVIEW_ID={:x}", review.finalize());
}
