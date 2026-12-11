use pretty_assertions::assert_eq;
use sigmaos_mktemp::{fill_template, mktemp, MktempOpts};
use std::fs;

#[test]
fn template_filled() {
    let t = fill_template("tmp.XXXXXX");
    assert!(t.starts_with("tmp."));
    assert_eq!(t.len(), "tmp.XXXXXX".len());
    assert!(!t.contains('X'));
}

#[test]
fn creates_file() {
    let p = mktemp("sigmkt-XXXXXX", &MktempOpts::default()).unwrap();
    assert!(p.exists());
    let _ = fs::remove_file(&p);
}

#[test]
fn creates_dir_with_flag() {
    let o = MktempOpts {
        directory: true,
        ..Default::default()
    };
    let p = mktemp("sigmkd-XXXXXX", &o).unwrap();
    assert!(p.is_dir());
    let _ = fs::remove_dir(&p);
}

#[test]
fn dry_run_does_not_create() {
    let o = MktempOpts {
        dry_run: true,
        ..Default::default()
    };
    let p = mktemp("sigmkn-XXXXXX", &o).unwrap();
    assert!(!p.exists());
}
