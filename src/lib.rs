//! mktemp — create temporary files or directories safely.
#![forbid(unsafe_code)]

use std::fs::{self, OpenOptions};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

static COUNTER: AtomicU64 = AtomicU64::new(0);

fn rand_suffix(len: usize) -> String {
    let mut x = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.subsec_nanos() as u64)
        .unwrap_or(0)
        ^ ((std::process::id() as u64) << 32)
        ^ COUNTER.fetch_add(1, Ordering::Relaxed);
    let mut s = String::with_capacity(len);
    for _ in 0..len {
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        s.push((b'a' + (x % 26) as u8) as char);
    }
    s
}

/// Replace the trailing run of 'X' characters with random letters.
pub fn fill_template(template: &str) -> String {
    let bytes = template.as_bytes();
    let mut end = bytes.len();
    while end > 0 && bytes[end - 1] == b'X' {
        end -= 1;
    }
    let xcount = bytes.len() - end;
    if xcount == 0 {
        return template.to_string();
    }
    let suffix = rand_suffix(xcount);
    format!("{}{}", &template[..end], suffix)
}

/// Options for mktemp.
#[derive(Debug, Default, Clone)]
pub struct MktempOpts {
    pub directory: bool,
    pub dry_run: bool,
    pub suffix: String,
    pub tmpdir: Option<String>,
}

/// Create a temp file/dir from `template` (must contain a trailing X-run).
/// Relative templates resolve against TMPDIR (or --tmpdir), default /tmp.
pub fn mktemp(template: &str, opts: &MktempOpts) -> io::Result<PathBuf> {
    let tmpdir = opts
        .tmpdir
        .clone()
        .or_else(|| std::env::var("TMPDIR").ok())
        .unwrap_or_else(|| "/tmp".into());

    for _ in 0..100 {
        let mut name = fill_template(template);
        if !opts.suffix.is_empty() {
            name.push_str(&opts.suffix);
        }
        let path = Path::new(&name);
        let full = if path.is_absolute() || name.contains('/') {
            PathBuf::from(&name)
        } else {
            Path::new(&tmpdir).join(&name)
        };
        if opts.dry_run {
            return Ok(full);
        }
        let res = if opts.directory {
            fs::create_dir(&full).map(|_| ())
        } else {
            OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&full)
                .map(|_| ())
        };
        match res {
            Ok(()) => return Ok(full),
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(e),
        }
    }
    Err(io::Error::new(
        io::ErrorKind::AlreadyExists,
        "too many collisions",
    ))
}
