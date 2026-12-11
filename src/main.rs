#![forbid(unsafe_code)]
use sigmaos_mktemp::{mktemp, MktempOpts};
use std::env;
use std::io::{self, Write};
use std::process::ExitCode;

fn main() -> ExitCode {
    let args: Vec<String> = env::args().skip(1).collect();
    if args.iter().any(|a| a == "--help" || a == "--version") {
        println!("Usage: mktemp [OPTION]... [TEMPLATE]\n\nCreate a temporary file or directory, safely, and print its name.\nTEMPLATE must contain at least 3 consecutive 'X's in last component.\n\n  -d, --directory   create a directory, not a file\n  -u, --dry-run     do not create anything; print a name\n  --suffix=SUFF     append SUFF to TEMPLATE\n  -p DIR, --tmpdir[=DIR]  interpret TEMPLATE relative to DIR\n      --help        display this help and exit\n      --version     output version information and exit");
        return ExitCode::SUCCESS;
    }
    let mut o = MktempOpts::default();
    let mut template: Option<String> = None;
    let mut i = 0;
    while i < args.len() {
        let a = &args[i];
        match a.as_str() {
            "-d" | "--directory" => o.directory = true,
            "-u" | "--dry-run" => o.dry_run = true,
            "--suffix" => {
                i += 1;
                if i < args.len() {
                    o.suffix = args[i].clone();
                }
            }
            s if s.starts_with("--suffix=") => o.suffix = s[9..].to_string(),
            "-p" | "--tmpdir" => {
                i += 1;
                if i < args.len() && !args[i].starts_with('-') {
                    o.tmpdir = Some(args[i].clone());
                } else {
                    o.tmpdir = Some("/tmp".into());
                }
            }
            s if s.starts_with("--tmpdir=") => o.tmpdir = Some(s[9..].to_string()),
            s if s.starts_with('-') && s.len() > 1 => {
                eprintln!("mktemp: invalid option -- '{}'", &s[1..2]);
                eprintln!("Try 'mktemp --help' for more information.");
                return ExitCode::from(1);
            }
            _ => template = Some(a.clone()),
        }
        i += 1;
    }
    let template = template.unwrap_or_else(|| "tmp.XXXXXXXXXX".to_string());
    if !template.contains("XXX") {
        eprintln!("mktemp: too few X's in template '{}'", template);
        eprintln!("Try 'mktemp --help' for more information.");
        return ExitCode::from(1);
    }
    match mktemp(&template, &o) {
        Ok(p) => {
            println!("{}", p.display());
            ExitCode::SUCCESS
        }
        Err(e) => {
            let _ = writeln!(io::stderr(), "mktemp: {}", e);
            ExitCode::from(1)
        }
    }
}
