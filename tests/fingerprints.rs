//! Exercise the actual build fingerprint without touching tracked source.
#[path = "../scripts/build.rs"]
mod build;

use sha2::{Digest, Sha256};

#[test]
fn changing_only_the_review_prompt_invalidates_assessments() {
    let mut review = Sha256::new();
    build::track(
        std::path::Path::new("src/inference/review.txt"),
        &mut Sha256::new(),
        &mut review,
    );
    let mut expected = Sha256::new();
    expected.update(Sha256::digest(include_bytes!(
        "../src/inference/review.txt"
    )));
    assert_eq!(review.finalize(), expected.finalize());
}
