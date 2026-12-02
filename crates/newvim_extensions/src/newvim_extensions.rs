//! Find, compare and create NewVim extensions in a local folder.
//!
//! An extension is a directory holding Zed's `extension.toml` and data files in Zed's layout
//! (`themes/`, `icon_themes/`, `languages/<name>/`, snippets), plus NewVim's `keymaps/` and
//! `tasks.json`. This crate only reads and writes files; applying them to the editor is the
//! app's job. See `docs/adr/0004-extensions.md`.

use serde::Deserialize;
use std::collections::hash_map::DefaultHasher;
use std::fmt;
use std::fs;
use std::hash::{Hash, Hasher};
use std::io;
use std::path::{Component, Path, PathBuf};

mod cli;
pub use cli::run_cli;

#[cfg(any(target_os = "macos", target_os = "linux"))]
mod install;
#[cfg(any(target_os = "macos", target_os = "linux"))]
pub use install::install;

#[cfg(test)]
mod tests;

/// The manifest file every extension directory must contain.
pub const MANIFEST: &str = "extension.toml";

/// Manifest keys, files and directories that need Zed's WASM extension host.
const CODE_KEYS: [&str; 8] = [
    "lib",
    "grammars",
    "language_servers",
    "debug_adapters",
    "debug_locators",
    "context_servers",
    "slash_commands",
    "language_model_providers",
];
const CODE_FILES: [&str; 3] = ["extension.wasm", "Cargo.toml", "grammars"];

/// One extension found by [`scan`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Extension {
    pub id: String,
    pub name: String,
    pub version: String,
    pub description: Option<String>,
    pub authors: Vec<String>,
    pub dir: PathBuf,
    pub level: Level,
    pub files: Files,
    /// Hash of the manifest and every contributed file's path and contents.
    fingerprint: u64,
}

/// Whether an extension can be loaded without the WASM extension host.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Level {
    /// Only data files: themes, languages using built-in grammars, snippets, keymaps, tasks.
    Data,
    /// Needs the WASM extension host; names the manifest key or file that requires it.
    Code(&'static str),
}

/// The files an extension contributes, as absolute paths, each list sorted.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Files {
    pub themes: Vec<PathBuf>,
    pub icon_themes: Vec<PathBuf>,
    /// Language directories, each holding a `config.toml` and its `*.scm` queries.
    pub languages: Vec<PathBuf>,
    /// Snippet files; the file stem is the language name, or `snippets` for all languages.
    pub snippets: Vec<PathBuf>,
    pub keymaps: Vec<PathBuf>,
    pub tasks: Option<PathBuf>,
}

/// A folder in the extensions directory that is not a loadable extension.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ScanError {
    pub dir: PathBuf,
    pub reason: String,
}

impl fmt::Display for ScanError {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        write!(f, "{}: {}", self.dir.display(), self.reason)
    }
}

/// Everything found in an extensions directory, both sorted by folder name.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Scan {
    pub extensions: Vec<Extension>,
    pub errors: Vec<ScanError>,
}

/// What differs between two scans, by extension id.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Changes<'a> {
    pub added: Vec<&'a Extension>,
    pub removed: Vec<&'a Extension>,
    /// `(old, new)`: unload the old contributions, then load the new ones.
    pub changed: Vec<(&'a Extension, &'a Extension)>,
}

impl Changes<'_> {
    pub fn is_empty(&self) -> bool {
        self.added.is_empty() && self.removed.is_empty() && self.changed.is_empty()
    }
}

impl Scan {
    /// What was added, removed or changed since `old`. An extension that broke counts as removed.
    pub fn changes_since<'a>(&'a self, old: &'a Scan) -> Changes<'a> {
        let find = |scan: &'a Scan, id: &str| scan.extensions.iter().find(|e| e.id == id);
        let mut changes = Changes::default();
        for new in &self.extensions {
            match find(old, &new.id) {
                None => changes.added.push(new),
                Some(old) if old != new => changes.changed.push((old, new)),
                Some(_) => {}
            }
        }
        changes.removed = old
            .extensions
            .iter()
            .filter(|old| find(self, &old.id).is_none())
            .collect();
        changes
    }
}

/// Reads every extension directory in `extensions_dir`. A missing directory is an empty scan;
/// a broken extension becomes an entry in [`Scan::errors`] and the scan goes on.
pub fn scan(extensions_dir: &Path) -> io::Result<Scan> {
    let entries = match fs::read_dir(extensions_dir) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Scan::default()),
        entries => entries?,
    };
    let mut dirs = Vec::new();
    for entry in entries {
        let path = entry?.path();
        let hidden = path
            .file_name()
            .is_some_and(|n| n.to_string_lossy().starts_with('.'));
        if path.is_dir() && !hidden {
            dirs.push(path);
        }
    }
    dirs.sort();

    let mut scan = Scan::default();
    for dir in dirs {
        let result = read_extension(&dir).and_then(|extension| {
            match scan.extensions.iter().find(|e| e.id == extension.id) {
                Some(first) => Err(format!(
                    "id \"{}\" is already used by {}",
                    extension.id,
                    first.dir.display()
                )),
                None => Ok(extension),
            }
        });
        match result {
            Ok(extension) => scan.extensions.push(extension),
            Err(reason) => scan.errors.push(ScanError { dir, reason }),
        }
    }
    Ok(scan)
}

#[derive(Deserialize)]
struct Manifest {
    id: String,
    name: String,
    version: String,
    #[serde(default)]
    description: Option<String>,
    #[serde(default)]
    authors: Vec<String>,
    #[serde(default)]
    snippets: Option<SnippetPaths>,
}

/// Zed accepts `snippets = "file"` or `snippets = ["file", ...]`.
#[derive(Deserialize)]
#[serde(untagged)]
enum SnippetPaths {
    One(String),
    Many(Vec<String>),
}

fn read_extension(dir: &Path) -> Result<Extension, String> {
    // Not a regular file (a pipe, a device): reading it could block forever.
    if !dir.join(MANIFEST).is_file() {
        return Err(format!("no {MANIFEST}"));
    }
    let text = fs::read_to_string(dir.join(MANIFEST)).map_err(|error| match error.kind() {
        io::ErrorKind::NotFound => format!("no {MANIFEST}"),
        _ => format!("cannot read {MANIFEST}: {error}"),
    })?;
    let invalid = |error: toml::de::Error| format!("invalid {MANIFEST}: {}", error.message());
    let table: toml::Table = toml::from_str(&text).map_err(invalid)?;
    let manifest: Manifest = toml::from_str(&text).map_err(invalid)?;

    let code_key = CODE_KEYS.into_iter().find(|key| match table.get(*key) {
        Some(toml::Value::Table(table)) => !table.is_empty(),
        Some(toml::Value::Array(array)) => !array.is_empty(),
        Some(_) => true,
        None => false,
    });
    let code_file = CODE_FILES.into_iter().find(|file| dir.join(file).exists());
    let level = code_file.or(code_key).map_or(Level::Data, Level::Code);

    let mut snippets = json_files(&dir.join("snippets"));
    snippets.extend(Some(dir.join("snippets.json")).filter(|path| path.is_file()));
    let declared = match manifest.snippets {
        None => Vec::new(),
        Some(SnippetPaths::One(path)) => vec![path],
        Some(SnippetPaths::Many(paths)) => paths,
    };
    for relative in declared {
        let inside = Path::new(&relative)
            .components()
            .all(|c| matches!(c, Component::Normal(_) | Component::CurDir));
        if !inside {
            return Err(format!(
                "snippets path \"{relative}\" leaves the extension folder"
            ));
        }
        let path: PathBuf = dir.join(&relative).components().collect();
        if !path.is_file() {
            return Err(format!("snippets file \"{relative}\" not found"));
        }
        snippets.push(path);
    }
    snippets.sort();
    snippets.dedup();

    let mut languages: Vec<PathBuf> = read_dir_sorted(&dir.join("languages"))
        .into_iter()
        .filter(|path| path.join("config.toml").is_file())
        .collect();
    languages.sort();

    let files = Files {
        themes: json_files(&dir.join("themes")),
        icon_themes: json_files(&dir.join("icon_themes")),
        languages,
        snippets,
        keymaps: json_files(&dir.join("keymaps")),
        tasks: Some(dir.join("tasks.json")).filter(|path| path.is_file()),
    };
    let fingerprint = fingerprint(dir, &files).map_err(|error| error.to_string())?;

    Ok(Extension {
        id: manifest.id,
        name: manifest.name,
        version: manifest.version,
        description: manifest.description,
        authors: manifest.authors,
        dir: dir.to_path_buf(),
        level,
        files,
        fingerprint,
    })
}

/// Entries of `dir`, sorted; empty when `dir` is missing.
fn read_dir_sorted(dir: &Path) -> Vec<PathBuf> {
    let mut paths: Vec<PathBuf> = fs::read_dir(dir)
        .into_iter()
        .flatten()
        .filter_map(|entry| Some(entry.ok()?.path()))
        .collect();
    paths.sort();
    paths
}

fn json_files(dir: &Path) -> Vec<PathBuf> {
    read_dir_sorted(dir)
        .into_iter()
        .filter(|path| path.is_file() && path.extension().is_some_and(|ext| ext == "json"))
        .collect()
}

// shortcut: hashes file contents on every scan, fine for folders of small text files;
// switch to modification times if scans of large extensions show up in profiles.
fn fingerprint(dir: &Path, files: &Files) -> io::Result<u64> {
    let mut paths = vec![dir.join(MANIFEST)];
    paths.extend(files.themes.iter().cloned());
    paths.extend(files.icon_themes.iter().cloned());
    paths.extend(files.snippets.iter().cloned());
    paths.extend(files.keymaps.iter().cloned());
    paths.extend(files.tasks.iter().cloned());
    for language in &files.languages {
        paths.extend(
            read_dir_sorted(language)
                .into_iter()
                .filter(|p| p.is_file()),
        );
    }
    let mut hasher = DefaultHasher::new();
    for path in paths {
        path.hash(&mut hasher);
        fs::read(&path)?.hash(&mut hasher);
    }
    Ok(hasher.finish())
}

/// A kind of file [`scaffold`] can add to a new extension.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Theme,
    Language,
    Snippets,
    Keymap,
    Tasks,
}

/// Creates `extensions_dir/<name>` with a manifest and one example file per kind, and returns
/// its path. Refuses an existing folder and names other than lowercase letters, digits and
/// dashes starting with a letter.
pub fn scaffold(extensions_dir: &Path, name: &str, kinds: &[Kind]) -> io::Result<PathBuf> {
    let valid = name.starts_with(|c: char| c.is_ascii_lowercase())
        && name
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-');
    if !valid {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            format!(
                "\"{name}\" is not a valid extension name: use lowercase letters, digits and dashes, starting with a letter"
            ),
        ));
    }
    let dir = extensions_dir.join(name);
    fs::create_dir_all(extensions_dir)?;
    fs::create_dir(&dir).map_err(|error| match error.kind() {
        io::ErrorKind::AlreadyExists => {
            io::Error::new(error.kind(), format!("{} already exists", dir.display()))
        }
        _ => error,
    })?;

    let title = name
        .split('-')
        .filter(|word| !word.is_empty())
        .map(|word| word[..1].to_uppercase() + &word[1..])
        .collect::<Vec<_>>()
        .join(" ");
    let fill = |template: &str| {
        template
            .replace("{{id}}", name)
            .replace("{{title}}", &title)
    };

    let mut files = vec![(
        PathBuf::from(MANIFEST),
        fill(include_str!("templates/extension.toml")),
    )];
    for kind in kinds {
        let (path, template) = match kind {
            Kind::Theme => (
                format!("themes/{name}.json"),
                include_str!("templates/theme.json"),
            ),
            Kind::Language => (
                format!("languages/{name}/config.toml"),
                include_str!("templates/config.toml"),
            ),
            Kind::Snippets => (
                "snippets/snippets.json".into(),
                include_str!("templates/snippets.json"),
            ),
            Kind::Keymap => (
                format!("keymaps/{name}.json"),
                include_str!("templates/keymap.json"),
            ),
            Kind::Tasks => ("tasks.json".into(), include_str!("templates/tasks.json")),
        };
        files.push((path.into(), fill(template)));
        if *kind == Kind::Language {
            files.push((
                format!("languages/{name}/highlights.scm").into(),
                include_str!("templates/highlights.scm").into(),
            ));
        }
    }

    let write_all = || -> io::Result<()> {
        for (path, contents) in &files {
            let path = dir.join(path);
            if let Some(parent) = path.parent() {
                fs::create_dir_all(parent)?;
            }
            fs::write(path, contents)?;
        }
        Ok(())
    };
    if let Err(error) = write_all() {
        // The folder is ours and incomplete; don't leave a half-made extension behind.
        fs::remove_dir_all(&dir).ok();
        return Err(error);
    }
    Ok(dir)
}
