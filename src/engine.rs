//! mktemp(1) engine — faithful port of src/mktemp.c plus the
//! lib/tempname.c gen_tempname_len machinery (62-char alphabet,
//! getrandom-backed names with LCG fallback, EEXIST retry loop).

use crate::{errno_str, quote_locale};
use std::fs::{self, DirBuilder, OpenOptions};
use std::io;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
use std::path::Path;

/// Options after getopt_long parsing (mktemp.c main).
#[derive(Default)]
pub struct MktempOpts {
    /// -d/--directory: create a directory instead of a file.
    pub directory: bool,
    /// -q/--quiet: suppress file/dir-creation diagnostics.
    pub quiet: bool,
    /// -u/--dry-run: do not create anything; print a name only.
    pub dry_run: bool,
    /// --suffix value (raw bytes).
    pub suffix: Option<Vec<u8>>,
    /// -p DIR / --tmpdir=DIR argument; None when flag given without arg.
    pub tmpdir_arg: Option<Vec<u8>>,
    /// use_dest_dir — set by -p, -t, or implied by missing template.
    pub use_dest_dir: bool,
    /// -t (deprecated) changes TMPDIR/dir precedence and forbids '/'.
    pub deprecated_t: bool,
}

/// Result of a mktemp run: exit code plus raw stdout/stderr bytes.
pub struct RunResult {
    /// Process exit status.
    pub code: u8,
    /// Bytes written to stdout.
    pub out: Vec<u8>,
    /// Bytes written to stderr.
    pub err: Vec<u8>,
}

const DEFAULT_TEMPLATE: &[u8] = b"tmp.XXXXXXXXXX";
const TMP_MAX: u32 = 238328; // glibc TMP_MAX == 62^3
const LETTERS: &[u8; 62] = b"abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789";
const BASE_62_POWER: u64 = 62u64.pow(10);

fn is_abs(p: &[u8]) -> bool {
    p.first() == Some(&b'/')
}

/// Index just past the last '/' (gnulib last_component offset form:
/// returns pointer; here we return the byte index of the last '/'
/// component start — `last_component(p) != p` iff a '/' exists).
fn last_component(p: &[u8]) -> usize {
    match p.iter().rposition(|&b| b == b'/') {
        Some(i) => i + 1,
        None => 0,
    }
}

/// gnulib file_name_concat: dir + '/' + file, collapsing a trailing
/// slash on dir (and a leading slash is NOT special-cased here —
/// callers guarantee file is relative).
fn file_name_concat(dir: &[u8], file: &[u8]) -> Vec<u8> {
    let mut v = Vec::with_capacity(dir.len() + 1 + file.len());
    v.extend_from_slice(dir);
    if !dir.ends_with(b"/") {
        v.push(b'/');
    }
    v.extend_from_slice(file);
    v
}

/// count_consecutive_X_s: number of 'X's at the end of s[..len].
fn count_consecutive_xs(s: &[u8], len: usize) -> usize {
    let mut n = 0;
    let mut l = len;
    while l > 0 && s[l - 1] == b'X' {
        n += 1;
        l -= 1;
    }
    n
}

// ------------------------------------------------------------------
// tempname.c port
// ------------------------------------------------------------------

/// getrandom(GRND_NONBLOCK) equivalent: 8 bytes from /dev/urandom.
/// Returns None on failure (GNU then falls back to LCG entropy).
fn random_bits() -> Option<u64> {
    let mut b = [0u8; 8];
    fs::File::open("/dev/urandom")
        .and_then(|mut f| io::Read::read_exact(&mut f, &mut b))
        .ok()?;
    Some(u64::from_ne_bytes(b))
}

/// mix_random_values from tempname.c.
fn mix_random_values(r: u64, s: u64) -> u64 {
    r.wrapping_mul(2862933555777941757).wrapping_add(3037000493) ^ s
}

struct Rng {
    /// LCG fallback state (only used when getrandom fails).
    lcg_state: u64,
    high_quality: bool,
}

impl Rng {
    fn new() -> Self {
        use std::time::{SystemTime, UNIX_EPOCH};
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos() as u64)
            .unwrap_or(0);
        Rng {
            lcg_state: now ^ ((std::process::id() as u64) << 32),
            high_quality: true,
        }
    }

    /// random_bits(&mut v, v): returns the random value; sets
    /// high_quality=false permanently once getrandom fails.
    fn bits(&mut self) -> u64 {
        if self.high_quality {
            if let Some(r) = random_bits() {
                return r;
            }
            self.high_quality = false;
        }
        // Fallback: clock-seeded LCG (GNU mixes clock()+CLOCK_REALTIME).
        self.lcg_state = mix_random_values(self.lcg_state, 0x9e3779b97f4a7c15);
        mix_random_values(self.lcg_state, std::process::id() as u64)
    }
}

/// tryfunc result: 0 = success, else errno.
fn try_create(path: &Path, kind: i32) -> i32 {
    // kind: 0=GT_FILE, 1=GT_DIR, 2=GT_NOCREATE
    match kind {
        0 => {
            // try_file: open(O_RDWR|O_CREAT|O_EXCL, 0600)
            match OpenOptions::new()
                .read(true)
                .write(true)
                .create_new(true)
                .mode(0o600)
                .open(path)
            {
                Ok(_f) => 0,
                Err(e) => e.raw_os_error().unwrap_or(libc::EIO),
            }
        }
        1 => {
            // try_dir: mkdir(0700) — mode masked by umask like C.
            match DirBuilder::new().mode(0o700).create(path) {
                Ok(()) => 0,
                Err(e) => e.raw_os_error().unwrap_or(libc::EIO),
            }
        }
        _ => {
            // try_nocreate: lstat; exists → EEXIST; ENOENT → ok.
            match fs::symlink_metadata(path) {
                Ok(_) => libc::EEXIST,
                Err(e) => match e.raw_os_error() {
                    Some(libc::ENOENT) => 0,
                    Some(libc::EOVERFLOW) => libc::EEXIST,
                    Some(n) => n,
                    None => libc::EIO,
                },
            }
        }
    }
}

/// gen_tempname_len port. `tmpl` is mutated in place; `suffix_len`
/// bytes at the end are preserved; the `x_len` 'X's immediately
/// before the suffix are randomized. `dry_run` selects GT_NOCREATE.
/// Returns Ok(()) or Err(errno).
fn gen_tempname_len(
    tmpl: &mut [u8],
    suffix_len: usize,
    x_len: usize,
    dry_run: bool,
    kind_is_dir: bool,
) -> Result<(), i32> {
    let len = tmpl.len();
    if len < x_len + suffix_len
        || tmpl[len - x_len - suffix_len..]
            .iter()
            .take(x_len)
            .any(|&b| b != b'X')
    {
        return Err(libc::EINVAL);
    }
    let x_start = len - x_len - suffix_len;
    let kind: i32 = if dry_run {
        2
    } else if kind_is_dir {
        1
    } else {
        0
    };
    let attempts: u32 = TMP_MAX.max(62 * 62 * 62);
    let mut rng = Rng::new();
    let mut v: u64;
    let mut vdigbuf: u64 = 0;
    let mut vdigits: u32 = 0;
    let biased_min = u64::MAX - u64::MAX % BASE_62_POWER;

    'attempts: for _ in 0..attempts {
        for i in 0..x_len {
            if vdigits == 0 {
                // Worry about bias only if the bits are high quality.
                loop {
                    v = rng.bits();
                    if !rng.high_quality || v < biased_min {
                        break;
                    }
                }
                vdigbuf = v;
                vdigits = 10; // BASE_62_DIGITS
            }
            tmpl[x_start + i] = LETTERS[(vdigbuf % 62) as usize];
            vdigbuf /= 62;
            vdigits -= 1;
        }
        let path = Path::new(std::ffi::OsStr::from_bytes(tmpl));
        let err = try_create(path, kind);
        if err == 0 {
            return Ok(());
        }
        if err != libc::EEXIST {
            return Err(err);
        }
        continue 'attempts;
    }
    Err(libc::EEXIST)
}

// ------------------------------------------------------------------
// mktemp.c main flow
// ------------------------------------------------------------------

fn fail_msg(err: &mut Vec<u8>, prog: &[u8], errno: i32, msg: &[u8]) {
    err.extend_from_slice(prog);
    err.extend_from_slice(b": ");
    err.extend_from_slice(msg);
    if errno != 0 {
        err.push(b':');
        err.push(b' ');
        err.extend_from_slice(&errno_str(errno));
    }
    err.push(b'\n');
}

fn try_help(err: &mut Vec<u8>, prog: &[u8]) {
    err.extend_from_slice(b"Try '");
    err.extend_from_slice(prog);
    err.extend_from_slice(b" --help' for more information.\n");
}

/// Run the mktemp flow. `templates` are the non-option operands
/// (0 or 1 — >1 is an error handled here to keep operand rules in
/// one place).
pub fn mktemp_run(prog: &[u8], templates: &[Vec<u8>], o: &MktempOpts) -> RunResult {
    let mut err: Vec<u8> = Vec::new();
    let mut code: u8 = 0;

    if templates.len() > 1 {
        err.extend_from_slice(prog);
        err.extend_from_slice(b": too many templates\n");
        try_help(&mut err, prog);
        return RunResult {
            code: 1,
            out: Vec::new(),
            err,
        };
    }

    // Template selection.
    let mut use_dest_dir = o.use_dest_dir;
    let template_arg: Vec<u8> = if templates.is_empty() {
        use_dest_dir = true;
        DEFAULT_TEMPLATE.to_vec()
    } else {
        templates[0].clone()
    };

    // --suffix handling: template must end in 'X'.
    let mut template: Vec<u8>;
    let suffix: Vec<u8>;
    if let Some(suf) = &o.suffix {
        if template_arg.last() != Some(&b'X') {
            let mut m = Vec::new();
            m.extend_from_slice(b"with --suffix, template ");
            m.extend_from_slice(&quote_locale(&template_arg));
            m.extend_from_slice(b" must end in X");
            fail_msg(&mut err, prog, 0, &m);
            return RunResult {
                code: 1,
                out: Vec::new(),
                err,
            };
        }
        template = template_arg.clone();
        template.extend_from_slice(suf);
        suffix = suf.clone();
    } else {
        template = template_arg.clone();
        // suffix = after last 'X', or end of string.
        suffix = match template.iter().rposition(|&b| b == b'X') {
            Some(i) => template[i + 1..].to_vec(),
            None => Vec::new(),
        };
    }

    // Suffix must not contain a directory separator.
    if !suffix.is_empty() && last_component(&suffix) != 0 {
        let mut m = Vec::new();
        m.extend_from_slice(b"invalid suffix ");
        m.extend_from_slice(&quote_locale(&suffix));
        m.extend_from_slice(b", contains directory separator");
        fail_msg(&mut err, prog, 0, &m);
        return RunResult {
            code: 1,
            out: Vec::new(),
            err,
        };
    }

    // x_count = consecutive X's just before the suffix.
    let suffix_len = suffix.len();
    let x_count = count_consecutive_xs(&template, template.len() - suffix_len);
    if x_count < 3 {
        let mut m = Vec::new();
        m.extend_from_slice(b"too few X's in template ");
        m.extend_from_slice(&quote_locale(&template));
        fail_msg(&mut err, prog, 0, &m);
        return RunResult {
            code: 1,
            out: Vec::new(),
            err,
        };
    }

    // --tmpdir / -t resolution.
    if use_dest_dir {
        let tmpdir_env = std::env::var_os("TMPDIR").map(|s| s.as_bytes().to_vec());
        let dest_dir: Vec<u8>;
        if o.deprecated_t {
            if let Some(e) = &tmpdir_env {
                if !e.is_empty() {
                    dest_dir = e.clone();
                } else if let Some(d) = &o.tmpdir_arg {
                    if !d.is_empty() {
                        dest_dir = d.clone();
                    } else {
                        dest_dir = b"/tmp".to_vec();
                    }
                } else {
                    dest_dir = b"/tmp".to_vec();
                }
            } else if let Some(d) = &o.tmpdir_arg {
                if !d.is_empty() {
                    dest_dir = d.clone();
                } else {
                    dest_dir = b"/tmp".to_vec();
                }
            } else {
                dest_dir = b"/tmp".to_vec();
            }
            if last_component(&template) != 0 {
                let mut m = Vec::new();
                m.extend_from_slice(b"invalid template, ");
                m.extend_from_slice(&quote_locale(&template));
                m.extend_from_slice(b", contains directory separator");
                fail_msg(&mut err, prog, 0, &m);
                return RunResult {
                    code: 1,
                    out: Vec::new(),
                    err,
                };
            }
        } else {
            if let Some(d) = &o.tmpdir_arg {
                if !d.is_empty() {
                    dest_dir = d.clone();
                } else {
                    dest_dir = tmpdir_env
                        .filter(|e| !e.is_empty())
                        .unwrap_or_else(|| b"/tmp".to_vec());
                }
            } else {
                dest_dir = tmpdir_env
                    .filter(|e| !e.is_empty())
                    .unwrap_or_else(|| b"/tmp".to_vec());
            }
            if is_abs(&template) {
                let mut m = Vec::new();
                m.extend_from_slice(b"invalid template, ");
                m.extend_from_slice(&quote_locale(&template));
                m.extend_from_slice(b"; with --tmpdir, it may not be absolute");
                fail_msg(&mut err, prog, 0, &m);
                return RunResult {
                    code: 1,
                    out: Vec::new(),
                    err,
                };
            }
        }
        template = file_name_concat(&dest_dir, &template);
    }

    // Diagnostic copy of the (possibly dir-prefixed) template.
    let diag_name = template.clone();
    let mut work = template.clone();

    // mkstemp_len / mkdtemp_len.
    let created_dir = o.directory;
    let gen_res = gen_tempname_len(&mut work, suffix_len, x_count, o.dry_run, created_dir);

    let mut out: Vec<u8> = Vec::new();
    if let Err(e) = gen_res {
        if !o.quiet {
            let mut m = Vec::new();
            m.extend_from_slice(if created_dir {
                b"failed to create directory via template "
            } else {
                b"failed to create file via template "
            });
            m.extend_from_slice(&quote_locale(&diag_name));
            fail_msg(&mut err, prog, e, &m);
        }
        code = 1;
    } else {
        out.extend_from_slice(&work);
        out.push(b'\n');
    }

    RunResult { code, out, err }
}
