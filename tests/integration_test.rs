// SPDX-License-Identifier: GPL-3.0-or-later
//! Tests for the SigmaOS mktemp port — engine-level checks plus a
//! binary-level GNU differential matrix (argv[0]-normalized via PATH
//! shims; generated names are normalized by stripping the random
//! X-run).

use pretty_assertions::assert_eq;
use sigmaos_mktemp::engine::{mktemp_run, MktempOpts};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

fn run(prog: &[u8], templates: &[&[u8]], o: &MktempOpts) -> (u8, Vec<u8>, Vec<u8>) {
    let t: Vec<Vec<u8>> = templates.iter().map(|s| s.to_vec()).collect();
    let r = mktemp_run(prog, &t, o);
    (r.code, r.out, r.err)
}

// ------------------------------------------------------------------
// Engine: template validation
// ------------------------------------------------------------------

#[test]
fn too_few_xs_is_error() {
    let (code, _out, err) = run(b"mktemp", &[b"ab"], &MktempOpts::default());
    assert_eq!(code, 1);
    assert!(err.starts_with(b"mktemp: too few X's in template"));
}

#[test]
fn too_many_templates_is_error() {
    let (code, _out, err) = run(b"mktemp", &[b"XXX", b"YYY"], &MktempOpts::default());
    assert_eq!(code, 1);
    assert!(err.starts_with(b"mktemp: too many templates\n"));
    assert!(err.windows(5).any(|w| w == b"Try '"));
}

#[test]
fn suffix_with_slash_is_error() {
    let (code, _out, err) = run(b"mktemp", &[b"XXX/a"], &MktempOpts::default());
    assert_eq!(code, 1);
    assert!(err.starts_with(b"mktemp: invalid suffix"));
    assert!(err.windows(2).any(|w| w == b"/a"));
}

#[test]
fn suffix_option_requires_trailing_x() {
    let o = MktempOpts {
        suffix: Some(b".txt".to_vec()),
        ..Default::default()
    };
    let (code, _out, err) = run(b"mktemp", &[b"abc"], &o);
    assert_eq!(code, 1);
    assert!(err.starts_with(b"mktemp: with --suffix, template"));
}

#[test]
fn tmpdir_rejects_absolute_template() {
    let o = MktempOpts {
        use_dest_dir: true,
        ..Default::default()
    };
    let (code, _out, err) = run(b"mktemp", &[b"/absXXX"], &o);
    assert_eq!(code, 1);
    assert!(err.starts_with(b"mktemp: invalid template,"));
    assert!(err.windows(2).any(|w| w == b"/a"));
}

#[test]
fn deprecated_t_rejects_slash_template() {
    let o = MktempOpts {
        use_dest_dir: true,
        deprecated_t: true,
        ..Default::default()
    };
    let (code, _out, err) = run(b"mktemp", &[b"a/bXXX"], &o);
    assert_eq!(code, 1);
    assert!(err.starts_with(b"mktemp: invalid template,"));
}

#[test]
fn missing_parent_dir_reports_errno() {
    let (code, _out, err) = run(
        b"mktemp",
        &[b"/nonexistent-dir-xyz-hopefully/XXX"],
        &MktempOpts::default(),
    );
    assert_eq!(code, 1);
    assert!(err.starts_with(b"mktemp: failed to create file via template"));
    assert!(err.windows(2).any(|w| w == b": "));
}

#[test]
fn quiet_suppresses_creation_error() {
    let o = MktempOpts {
        quiet: true,
        ..Default::default()
    };
    let (code, out, err) = run(b"mktemp", &[b"/nonexistent-dir-xyz-hopefully/XXX"], &o);
    assert_eq!(code, 1);
    assert!(out.is_empty());
    assert!(err.is_empty());
}

// ------------------------------------------------------------------
// Engine: creation semantics
// ------------------------------------------------------------------

#[test]
fn creates_file_mode_600() {
    let dir = std::env::temp_dir().join(format!("mkt-{}", std::process::id()));
    let _ = fs::create_dir_all(&dir);
    let tmpl = dir.join("sigfile-XXXXXX");
    let t = tmpl.as_os_str().as_encoded_bytes().to_vec();
    let (code, out, _err) = run(b"mktemp", &[t.as_slice()], &MktempOpts::default());
    assert_eq!(code, 0);
    let name = String::from_utf8(out.trim_ascii().to_vec()).unwrap();
    let p = Path::new(&name);
    assert!(p.is_file());
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(p.metadata().unwrap().permissions().mode() & 0o777, 0o600);
    }
    fs::remove_file(p).unwrap();
    fs::remove_dir(&dir).ok();
}

#[test]
fn creates_dir_mode_700() {
    let dir = std::env::temp_dir().join(format!("mktd-{}", std::process::id()));
    let _ = fs::create_dir_all(&dir);
    let tmpl = dir.join("sigdir-XXXXXX");
    let t = tmpl.as_os_str().as_encoded_bytes().to_vec();
    let o = MktempOpts {
        directory: true,
        ..Default::default()
    };
    let (code, out, _err) = run(b"mktemp", &[t.as_slice()], &o);
    assert_eq!(code, 0);
    let name = String::from_utf8(out.trim_ascii().to_vec()).unwrap();
    let p = Path::new(&name);
    assert!(p.is_dir());
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(p.metadata().unwrap().permissions().mode() & 0o777, 0o700);
    }
    fs::remove_dir(p).unwrap();
    fs::remove_dir(&dir).ok();
}

#[test]
fn dry_run_creates_nothing() {
    let dir = std::env::temp_dir().join(format!("mktu-{}", std::process::id()));
    let _ = fs::create_dir_all(&dir);
    let tmpl = dir.join("sigdry-XXXXXX");
    let t = tmpl.as_os_str().as_encoded_bytes().to_vec();
    let o = MktempOpts {
        dry_run: true,
        ..Default::default()
    };
    let (code, out, _err) = run(b"mktemp", &[t.as_slice()], &o);
    assert_eq!(code, 0);
    let name = String::from_utf8(out.trim_ascii().to_vec()).unwrap();
    assert!(!Path::new(&name).exists());
    fs::remove_dir(&dir).ok();
}

#[test]
fn suffix_is_appended() {
    let dir = std::env::temp_dir().join(format!("mkts-{}", std::process::id()));
    let _ = fs::create_dir_all(&dir);
    let tmpl = dir.join("sigsuf-XXX");
    let t = tmpl.as_os_str().as_encoded_bytes().to_vec();
    let o = MktempOpts {
        suffix: Some(b".log".to_vec()),
        ..Default::default()
    };
    let (code, out, _err) = run(b"mktemp", &[t.as_slice()], &o);
    assert_eq!(code, 0);
    let name = String::from_utf8(out.trim_ascii().to_vec()).unwrap();
    assert!(name.ends_with(".log"));
    assert!(Path::new(&name).is_file());
    fs::remove_file(&name).unwrap();
    fs::remove_dir(&dir).ok();
}

#[test]
fn tmpdir_prefixes_template() {
    let base = std::env::temp_dir().join(format!("mktt-{}", std::process::id()));
    let _ = fs::create_dir_all(&base);
    let o = MktempOpts {
        use_dest_dir: true,
        tmpdir_arg: Some(base.as_os_str().as_encoded_bytes().to_vec()),
        ..Default::default()
    };
    let (code, out, _err) = run(b"mktemp", &[b"preXXXpost"], &o);
    assert_eq!(code, 0);
    let name = String::from_utf8(out.trim_ascii().to_vec()).unwrap();
    assert!(name.starts_with(&format!("{}/pre", base.display())));
    assert!(name.ends_with("post"));
    assert!(Path::new(&name).is_file());
    fs::remove_file(&name).unwrap();
    fs::remove_dir(&base).ok();
}

// ------------------------------------------------------------------
// Binary-level GNU differential tests
// ------------------------------------------------------------------

fn shim_dir(bin: &Path, tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("mktshim-{}-{}", std::process::id(), tag));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    let _ = fs::remove_file(dir.join("mktemp"));
    std::os::unix::fs::symlink(bin, dir.join("mktemp")).unwrap();
    dir
}

/// Strip the random X-run from a generated name so GNU and SigmaOS
/// outputs can be compared. `template` is the operand template;
/// `x_count` consecutive X's precede the suffix.
fn normalize(out: &[u8], template: &[u8]) -> Vec<u8> {
    // Find the X-run: last run of >=3 X's before any suffix.
    let t = template;
    // suffix = after last 'X'
    let last_x = t.iter().rposition(|&b| b == b'X');
    let (x_start, x_len) = match last_x {
        Some(i) => {
            let mut s = i;
            while s > 0 && t[s - 1] == b'X' {
                s -= 1;
            }
            // extend run backwards fully
            let mut e = i;
            while e + 1 < t.len() && t[e + 1] == b'X' {
                e += 1;
            }
            (s, e - s + 1)
        }
        None => (t.len(), 0),
    };
    let mut v = out.to_vec();
    // The generated name shares the template's prefix up to x_start
    // (modulo a --tmpdir dir prefix we don't use in these tests).
    // Replace the x_len chars at offset x_start..x_start+x_len with 'R'.
    if x_len >= 3 && v.len() >= x_start + x_len {
        for i in x_start..x_start + x_len {
            if i < v.len() && v[i].is_ascii_alphanumeric() {
                v[i] = b'R';
            }
        }
    }
    v
}

fn assert_case(args: &[&str], template: &[u8]) {
    let exe = env!("CARGO_BIN_EXE_mktemp");
    let ours_dir = shim_dir(Path::new(exe), "ours");
    let gnu_dir = shim_dir(Path::new("/usr/bin/mktemp"), "gnu");

    let gdir = std::env::temp_dir().join(format!("mktcase-g-{}", std::process::id()));
    let sdir = std::env::temp_dir().join(format!("mktcase-s-{}", std::process::id()));
    let _ = fs::remove_dir_all(&gdir);
    let _ = fs::remove_dir_all(&sdir);
    fs::create_dir_all(&gdir).unwrap();
    fs::create_dir_all(&sdir).unwrap();

    let g = Command::new("mktemp")
        .args(args)
        .current_dir(&gdir)
        .env("PATH", format!("{}:/usr/bin:/bin", gnu_dir.display()))
        .output()
        .unwrap();
    let o = Command::new("mktemp")
        .args(args)
        .current_dir(&sdir)
        .env("PATH", format!("{}:/usr/bin:/bin", ours_dir.display()))
        .output()
        .unwrap();

    let gn = normalize(&g.stdout, template);
    let sn = normalize(&o.stdout, template);
    assert_eq!(gn, sn, "stdout differs for args {:?}", args);
    assert_eq!(g.stderr, o.stderr, "stderr differs for args {:?}", args);
    assert_eq!(
        g.status.code(),
        o.status.code(),
        "rc differs for {:?}",
        args
    );

    // Both should have created the same number of entries.
    let gc = fs::read_dir(&gdir).unwrap().count();
    let sc = fs::read_dir(&sdir).unwrap().count();
    assert_eq!(gc, sc, "created-entry count differs for {:?}", args);

    let _ = fs::remove_dir_all(&gdir);
    let _ = fs::remove_dir_all(&sdir);
}

#[test]
fn gnu_differential_matrix() {
    // Deterministic-error cases (no name normalization needed).
    for args in [
        vec!["--bogus"],
        vec!["--suffix"],
        vec!["-p"],
        vec!["a", "b"],
        vec!["XXX", "--suffix=/s"],
        vec!["--suffix=/s", "XXX"],
        vec!["XX"],
        vec!["abc"],
        vec!["--", "-d"],
        vec!["-t", "a/bXXX"],
        vec!["-p", "/tmp", "/absXXX"],
        vec!["--directory=x"],
        vec!["--tmpdir", "/x", "XXX"],
    ] {
        assert_case(&args, b"");
    }
    // Creation cases — names normalized.
    for (args, tmpl) in [
        (vec!["XXX"], &b"XXX"[..]),
        (vec!["-d", "XXX"], &b"XXX"[..]),
        (vec!["-u", "XXX"], &b"XXX"[..]),
        (vec!["--dry-run", "--directory", "XXX"], &b"XXX"[..]),
        (vec!["fooXXbarXXX"], &b"fooXXbarXXX"[..]),
        (vec!["XXX.txt"], &b"XXX.txt"[..]),
        (vec!["--suffix=.log", "XXX"], &b"XXX"[..]),
        (vec!["--suffix", ".log", "XXX"], &b"XXX"[..]),
        (vec!["-q", "/nonexistent-dir-xyz/XXX"], &b"XXX"[..]),
        (vec!["-du", "preXXXXXXpost"], &b"preXXXXXXpost"[..]),
    ] {
        assert_case(&args, tmpl);
    }
}

#[test]
fn gnu_help_version_identical() {
    let exe = env!("CARGO_BIN_EXE_mktemp");
    let ours_dir = shim_dir(Path::new(exe), "hv-ours");
    let gnu_dir = shim_dir(Path::new("/usr/bin/mktemp"), "hv-gnu");
    for flag in ["--help", "--version", "-V"] {
        let g = Command::new("mktemp")
            .arg(flag)
            .env("PATH", format!("{}:/usr/bin:/bin", gnu_dir.display()))
            .output()
            .unwrap();
        let o = Command::new("mktemp")
            .arg(flag)
            .env("PATH", format!("{}:/usr/bin:/bin", ours_dir.display()))
            .output()
            .unwrap();
        assert_eq!(g.stdout, o.stdout, "{} stdout", flag);
        assert_eq!(g.status.code(), o.status.code());
    }
}
