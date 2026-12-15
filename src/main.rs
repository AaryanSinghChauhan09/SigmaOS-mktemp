// SPDX-License-Identifier: GPL-3.0-or-later
//! CLI for the SigmaOS `mktemp` port — faithful to GNU coreutils
//! mktemp: getopt_long "dp:qtuV" (permuting), unique-prefix long
//! options, --suffix/--tmpdir argument rules, -V version alias,
//! verbatim argv[0] diagnostics, GNU-exact --help/--version.
#![forbid(unsafe_code)]

use sigmaos_mktemp::engine::{mktemp_run, MktempOpts};
use sigmaos_mktemp::lc_messages_is_en;
use std::env;
use std::io::{self, Write};
use std::os::unix::ffi::OsStrExt;
use std::process::ExitCode;

fn prog() -> Vec<u8> {
    env::args_os()
        .next()
        .map(|s| s.as_bytes().to_vec())
        .unwrap_or_else(|| b"mktemp".to_vec())
}

fn stderr_write(b: &[u8]) {
    let _ = std::io::stderr().write_all(b);
}

const HELP: &str = r#"Usage: %s [OPTION]... [TEMPLATE]
Create a temporary file or directory, safely, and print its name.
TEMPLATE must contain at least 3 consecutive 'X's in last component.
If TEMPLATE is not specified, use tmp.XXXXXXXXXX, and --tmpdir is implied.
Files are created u+rw, and directories u+rwx, minus umask restrictions.

  -d, --directory     create a directory, not a file
  -u, --dry-run       do not create anything; merely print a name (unsafe)
  -q, --quiet         suppress diagnostics about file/dir-creation failure
      --suffix=SUFF   append SUFF to TEMPLATE; SUFF must not contain a slash.
                        This option is implied if TEMPLATE does not end in X
  -p DIR, --tmpdir[=DIR]  interpret TEMPLATE relative to DIR; if DIR is not
                        specified, use $TMPDIR if set, else /tmp.  With
                        this option, TEMPLATE must not be an absolute name;
                        unlike with -t, TEMPLATE may contain slashes, but
                        mktemp creates only the final component
  -t                  interpret TEMPLATE as a single file name component,
                        relative to a directory: $TMPDIR, if set; else the
                        directory specified via -p; else /tmp [deprecated]
      --help        display this help and exit
      --version     output version information and exit

GNU coreutils online help: <https://www.gnu.org/software/coreutils/>
Full documentation <https://www.gnu.org/software/coreutils/mktemp>
or available locally via: info '(coreutils) mktemp invocation'
"#;

const TRANSLATION_BUGS: &str =
    "Report any translation bugs to <https://translationproject.org/team/>\n";

const VERSION: &str = "mktemp (GNU coreutils) 9.4\n\
Copyright (C) 2023 Free Software Foundation, Inc.\n\
License GPLv3+: GNU GPL version 3 or later <https://gnu.org/licenses/gpl.html>.\n\
This is free software: you are free to change and redistribute it.\n\
There is NO WARRANTY, to the extent permitted by law.\n\
\n\
Written by Jim Meyering and Eric Blake.\n";

fn usage_success() -> ! {
    let p = prog();
    let mut out = Vec::new();
    let mut rest = HELP.as_bytes();
    if let Some(i) = rest.windows(2).position(|w| w == b"%s") {
        out.extend_from_slice(&rest[..i]);
        out.extend_from_slice(&p);
        rest = &rest[i + 2..];
    }
    out.extend_from_slice(rest);
    if !lc_messages_is_en() {
        // emit_ancillary_info prints the note between the online-help
        // line and the "Full documentation" line.
        let marker = b"\nFull documentation";
        if let Some(i) = out.windows(marker.len()).position(|w| w == marker) {
            let tail: Vec<u8> = out.split_off(i + 1);
            out.extend_from_slice(TRANSLATION_BUGS.as_bytes());
            out.extend_from_slice(&tail);
        } else {
            out.extend_from_slice(TRANSLATION_BUGS.as_bytes());
        }
    }
    let _ = std::io::stdout().write_all(&out);
    std::process::exit(0);
}

fn try_help() -> ! {
    let mut m = b"Try '".to_vec();
    m.extend_from_slice(&prog());
    m.extend_from_slice(b" --help' for more information.\n");
    stderr_write(&m);
    std::process::exit(1);
}

fn getopt_error(msg: &[u8]) -> ! {
    let mut m = prog();
    m.extend_from_slice(b": ");
    m.extend_from_slice(msg);
    m.push(b'\n');
    stderr_write(&m);
    try_help();
}

const SUFFIX_OPT: i32 = i32::MAX; // CHAR_MAX + 1 pseudo-option

#[derive(Clone, Copy, PartialEq)]
enum HasArg {
    None,
    Required,
    Optional,
}

struct LongOpt {
    name: &'static [u8],
    code: i32,
    has_arg: HasArg,
}

// Order matches mktemp.c longopts[].
const LONGOPTS: &[LongOpt] = &[
    LongOpt {
        name: b"directory",
        code: b'd' as i32,
        has_arg: HasArg::None,
    },
    LongOpt {
        name: b"quiet",
        code: b'q' as i32,
        has_arg: HasArg::None,
    },
    LongOpt {
        name: b"dry-run",
        code: b'u' as i32,
        has_arg: HasArg::None,
    },
    LongOpt {
        name: b"suffix",
        code: SUFFIX_OPT,
        has_arg: HasArg::Required,
    },
    LongOpt {
        name: b"tmpdir",
        code: b'p' as i32,
        has_arg: HasArg::Optional,
    },
    LongOpt {
        name: b"help",
        code: -2,
        has_arg: HasArg::None,
    },
    LongOpt {
        name: b"version",
        code: -3,
        has_arg: HasArg::None,
    },
];

fn apply_flag(o: &mut MktempOpts, code: i32, arg: Option<&[u8]>) {
    match code {
        c if c == b'd' as i32 => o.directory = true,
        c if c == b'q' as i32 => o.quiet = true,
        c if c == b'u' as i32 => o.dry_run = true,
        c if c == b't' as i32 => {
            o.use_dest_dir = true;
            o.deprecated_t = true;
        }
        c if c == b'p' as i32 => {
            o.use_dest_dir = true;
            o.tmpdir_arg = arg.map(|a| a.to_vec());
        }
        SUFFIX_OPT => o.suffix = arg.map(|a| a.to_vec()),
        -2 => usage_success(),
        -3 => {
            let _ = std::io::stdout().write_all(VERSION.as_bytes());
            std::process::exit(0);
        }
        c if c == b'V' as i32 => {
            let _ = std::io::stdout().write_all(VERSION.as_bytes());
            std::process::exit(0);
        }
        _ => unreachable!(),
    }
}

/// getopt_long("dp:qtuV") — permuting, unique-prefix long options.
/// Returns (opts, operands). Exits on parse errors like GNU.
fn parse_args(args: &[Vec<u8>]) -> (MktempOpts, Vec<Vec<u8>>) {
    let mut o = MktempOpts::default();
    let mut operands: Vec<Vec<u8>> = Vec::new();
    // glibc getopt: POSIXLY_CORRECT stops option scanning at the
    // first non-option operand.
    let posix = env::var_os("POSIXLY_CORRECT").is_some();
    let mut options = true;
    let mut i = 0;
    while i < args.len() {
        let a = &args[i];
        if options && a.as_slice() == b"--" {
            options = false;
        } else if options && a.len() > 2 && a[0] == b'-' && a[1] == b'-' {
            let body = &a[2..];
            let eq = body.iter().position(|&b| b == b'=');
            let (name, inline_arg) = match eq {
                Some(p) => (&body[..p], Some(&body[p + 1..])),
                None => (body, None),
            };
            if name.is_empty() {
                getopt_error(b"unrecognized option '--'");
            }
            let mut found: Option<&LongOpt> = LONGOPTS.iter().find(|o| o.name == name);
            if found.is_none() {
                let matches: Vec<&LongOpt> = LONGOPTS
                    .iter()
                    .filter(|o| o.name.len() > name.len() && o.name.starts_with(name))
                    .collect();
                // glibc: prefix candidates with identical
                // (has_arg, flag, val) are not ambiguous.
                if !matches.is_empty() && matches.iter().all(|m| m.code == matches[0].code) {
                    found = Some(matches[0]);
                } else if matches.len() > 1 {
                    let mut msg = b"option '--".to_vec();
                    msg.extend_from_slice(name);
                    msg.extend_from_slice(b"' is ambiguous; possibilities:");
                    for m in &matches {
                        msg.extend_from_slice(b" '--");
                        msg.extend_from_slice(m.name);
                        msg.push(b'\'');
                    }
                    getopt_error(&msg);
                }
            }
            match found {
                None => {
                    let mut msg = b"unrecognized option '--".to_vec();
                    msg.extend_from_slice(name);
                    msg.push(b'\'');
                    getopt_error(&msg);
                }
                Some(lo) => match lo.has_arg {
                    HasArg::None => {
                        if inline_arg.is_some() {
                            let mut msg = b"option '--".to_vec();
                            msg.extend_from_slice(lo.name);
                            msg.extend_from_slice(b"' doesn't allow an argument");
                            getopt_error(&msg);
                        }
                        apply_flag(&mut o, lo.code, None);
                    }
                    HasArg::Required => {
                        let arg: Vec<u8> = match inline_arg {
                            Some(v) => v.to_vec(),
                            None => {
                                i += 1;
                                if i >= args.len() {
                                    let mut msg = b"option '--".to_vec();
                                    msg.extend_from_slice(lo.name);
                                    msg.extend_from_slice(b"' requires an argument");
                                    getopt_error(&msg);
                                }
                                args[i].clone()
                            }
                        };
                        apply_flag(&mut o, lo.code, Some(&arg));
                    }
                    HasArg::Optional => {
                        // --tmpdir takes an argument only via '='.
                        apply_flag(&mut o, lo.code, inline_arg);
                    }
                },
            }
        } else if options && a.len() > 1 && a[0] == b'-' {
            // Short-option bundle.
            let mut j = 1;
            while j < a.len() {
                let c = a[j];
                match c {
                    b'd' | b'q' | b't' | b'u' | b'V' => {
                        apply_flag(&mut o, c as i32, None);
                        j += 1;
                    }
                    b'p' => {
                        // -p requires an argument: rest of bundle or next argv.
                        let arg: Vec<u8> = if j + 1 < a.len() {
                            a[j + 1..].to_vec()
                        } else {
                            i += 1;
                            if i >= args.len() {
                                let msg = b"option requires an argument -- 'p'".to_vec();
                                getopt_error(&msg);
                            }
                            args[i].clone()
                        };
                        apply_flag(&mut o, c as i32, Some(&arg));
                        j = a.len();
                    }
                    _ => {
                        let mut msg = b"invalid option -- '".to_vec();
                        msg.push(c);
                        msg.push(b'\'');
                        getopt_error(&msg);
                    }
                }
            }
        } else {
            operands.push(a.clone());
            if posix {
                options = false;
            }
        }
        i += 1;
    }
    (o, operands)
}

fn main() -> ExitCode {
    let args: Vec<Vec<u8>> = env::args_os()
        .skip(1)
        .map(|s| s.as_bytes().to_vec())
        .collect();
    let (o, operands) = parse_args(&args);
    let r = mktemp_run(&prog(), &operands, &o);
    let _ = io::stdout().write_all(&r.out);
    let _ = io::stderr().write_all(&r.err);
    ExitCode::from(r.code)
}
