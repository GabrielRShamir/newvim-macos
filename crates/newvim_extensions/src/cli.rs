use crate::{Kind, Level, scaffold, scan};
use std::io::{self, Write};
use std::path::{Path, PathBuf};

pub(crate) const USAGE: &str = "\
usage: newvim ext new <name> [--theme] [--language] [--snippets] [--keymap] [--tasks] [--dir PATH]
       newvim ext list
       newvim ext path
";

const KIND_FLAGS: [(&str, Kind); 5] = [
    ("--theme", Kind::Theme),
    ("--language", Kind::Language),
    ("--snippets", Kind::Snippets),
    ("--keymap", Kind::Keymap),
    ("--tasks", Kind::Tasks),
];

enum Failure {
    Usage,
    Error(String),
}

impl From<io::Error> for Failure {
    fn from(error: io::Error) -> Self {
        Failure::Error(error.to_string())
    }
}

/// Runs `newvim ext <args>` and returns the process exit code: 0 on success, 1 on failure,
/// 2 on bad usage. `default_dir` is the extensions folder the app loads from.
pub fn run_cli(args: &[String], default_dir: &Path, out: &mut dyn Write) -> i32 {
    let result = match args.first().map(String::as_str) {
        Some("help" | "--help" | "-h") => out.write_all(USAGE.as_bytes()).map_err(Failure::from),
        _ => run(args, default_dir, out),
    };
    match result {
        Ok(()) => 0,
        Err(Failure::Usage) => {
            out.write_all(USAGE.as_bytes()).ok();
            2
        }
        Err(Failure::Error(message)) => {
            writeln!(out, "error: {message}").ok();
            1
        }
    }
}

fn run(args: &[String], default_dir: &Path, out: &mut dyn Write) -> Result<(), Failure> {
    match args {
        [command, rest @ ..] if command == "new" => {
            let mut name = None;
            let mut kinds = Vec::new();
            let mut dir = default_dir.to_path_buf();
            let mut rest = rest.iter();
            while let Some(arg) = rest.next() {
                if let Some((_, kind)) = KIND_FLAGS.iter().find(|(flag, _)| flag == arg) {
                    kinds.push(*kind);
                } else if arg == "--dir" {
                    dir = PathBuf::from(rest.next().ok_or(Failure::Usage)?);
                } else if arg.starts_with('-') || name.is_some() {
                    return Err(Failure::Usage);
                } else {
                    name = Some(arg.as_str());
                }
            }
            let path = scaffold(&dir, name.ok_or(Failure::Usage)?, &kinds)?;
            writeln!(out, "Created {}", path.display())?;
            if dir == default_dir {
                writeln!(
                    out,
                    "NewVim loads it on start and reloads it when its files change."
                )?;
            }
        }
        [command] if command == "list" => {
            let found = scan(default_dir)?;
            if found.extensions.is_empty() && found.errors.is_empty() {
                writeln!(out, "No extensions in {}", default_dir.display())?;
            }
            for extension in &found.extensions {
                let level = match extension.level {
                    Level::Data => "data".to_string(),
                    Level::Code(because) => format!("code ({because})"),
                };
                writeln!(
                    out,
                    "{} {}  {}  {}",
                    extension.id,
                    extension.version,
                    level,
                    extension.dir.display()
                )?;
            }
            for error in &found.errors {
                writeln!(out, "broken  {error}")?;
            }
        }
        [command] if command == "path" => writeln!(out, "{}", default_dir.display())?,
        _ => return Err(Failure::Usage),
    }
    Ok(())
}
