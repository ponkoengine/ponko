//! Recording which render pipelines a run used, and warming them at launch:
//! the manifest's merge and the warmup's progress.

use ponko::render::{PipelineManifest, PipelineWarmup};

fn manifest(lines: &[&str]) -> PipelineManifest {
    let mut text = String::from("ponko-pipelines 1\n");
    for l in lines {
        text.push_str(l);
        text.push('\n');
    }
    PipelineManifest::from_text(&text).expect("a valid manifest")
}

#[test]
fn merging_two_runs_lists_every_variant_once_in_a_stable_order() {
    let mut a = manifest(&["00000000000000ab 3", "0000000000000001 0"]);
    let b = manifest(&["00000000000000ab 3", "00000000000000ab 1", "00000000000000ff 2"]);
    a.merge(&b);
    // The shared entry is kept once; the rest are added, sorted by hash
    // then variant, so the saved text doesn't depend on which run came first.
    assert_eq!(a.len(), 4);
    assert_eq!(
        a.to_text(),
        "ponko-pipelines 1\n\
         0000000000000001 0\n\
         00000000000000ab 1\n\
         00000000000000ab 3\n\
         00000000000000ff 2\n"
    );
    let mut other_way = b.clone();
    other_way.merge(&manifest(&["00000000000000ab 3", "0000000000000001 0"]));
    assert_eq!(other_way, a);
}

#[test]
fn merging_an_empty_manifest_changes_nothing_and_into_an_empty_one_copies_it() {
    let full = manifest(&["0000000000000002 5", "0000000000000001 4"]);
    let mut same = full.clone();
    same.merge(&PipelineManifest::default());
    assert_eq!(same, full);

    let mut empty = PipelineManifest::default();
    assert!(empty.is_empty());
    empty.merge(&full);
    assert_eq!(empty, full);
    assert_eq!(empty.len(), 2);
}

#[test]
fn a_manifest_with_a_wrong_header_or_a_broken_line_is_not_read() {
    assert_eq!(PipelineManifest::from_text(""), None);
    assert_eq!(
        PipelineManifest::from_text("ponko-pipelines 2\n00000000000000ab 3\n"),
        None
    );
    assert_eq!(PipelineManifest::from_text("ponko-pipelines 1\nnot-hex 3\n"), None);
    assert_eq!(
        PipelineManifest::from_text("ponko-pipelines 1\n00000000000000ab 300\n"),
        None
    );
    assert_eq!(
        PipelineManifest::from_text("ponko-pipelines 1\n00000000000000ab\n"),
        None
    );
    // Blank lines and surrounding spaces are fine.
    let m = PipelineManifest::from_text("  ponko-pipelines 1 \n\n 00000000000000ab 3 \n\n").unwrap();
    assert_eq!(m, manifest(&["00000000000000ab 3"]));
}

fn warmup(built: usize, total: usize) -> PipelineWarmup {
    let mut w = PipelineWarmup::default();
    w.built = built;
    w.total = total;
    w
}

#[test]
fn warmup_progress_runs_from_zero_to_one() {
    let start = warmup(0, 8);
    assert_eq!(start.fraction(), 0.0);
    assert!(!start.done());

    let partway = warmup(3, 8);
    assert_eq!(partway.fraction(), 0.375);
    assert!(!partway.done());

    let finished = warmup(8, 8);
    assert_eq!(finished.fraction(), 1.0);
    assert!(finished.done());
}

#[test]
fn a_warmup_with_nothing_to_build_is_done_and_full() {
    // A loading bar must not divide by zero or stay empty when every
    // pipeline was already cached.
    let nothing = PipelineWarmup::default();
    assert_eq!(nothing.fraction(), 1.0);
    assert!(nothing.done());
}
