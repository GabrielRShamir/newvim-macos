//! Bring a Vim, Neovim or Emacs configuration into NewVim.
//!
//! `newvim_import` does the translation; this file puts the result where NewVim reads
//! it: settings are merged into `settings.json` key by key (comments and everything else
//! in the file stay as they are), and key bindings go to their own file in `keymaps/`,
//! so an import can be undone by deleting that one file.

use std::path::{Path, PathBuf};

use anyhow::{Context as _, Result};
use newvim_import::{Import, Source};
use serde_json::Value;

/// What an import did, for the report shown to the user.
pub struct Applied {
    pub import: Import,
    pub keymap_file: Option<PathBuf>,
}

impl Applied {
    pub fn report(&self, source: &Path, settings_file: &Path) -> String {
        let mut report = format!("Imported {}\n\n{}", source.display(), self.import.report());
        if !self.import.settings.is_empty() {
            report.push_str(&format!(
                "\nSettings were merged into {}\n",
                settings_file.display()
            ));
        }
        if let Some(keymap_file) = &self.keymap_file {
            report.push_str(&format!(
                "Key bindings were written to {}\nDelete that file to undo them.\n",
                keymap_file.display()
            ));
        }
        report
    }
}

/// Translate `source` and write the result into `settings_file` and `keymaps_dir`.
pub fn import_file(source: &Path, settings_file: &Path, keymaps_dir: &Path) -> Result<Applied> {
    let kind = Source::detect(source).with_context(|| {
        format!(
            "cannot tell what kind of config {} is; expected .vimrc, init.vim, init.lua, init.el or .emacs",
            source.display()
        )
    })?;
    let text =
        std::fs::read_to_string(source).with_context(|| format!("reading {}", source.display()))?;
    let import = newvim_import::import(kind, &text);

    if !import.settings.is_empty() {
        // First run: start from the commented template rather than a bare object.
        // Any other read error stops here: writing would replace a file we could not read.
        let current = match std::fs::read_to_string(settings_file) {
            Ok(current) => current,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                settings::initial_user_settings_content().into_owned()
            }
            Err(error) => {
                return Err(error).with_context(|| format!("reading {}", settings_file.display()));
            }
        };
        if let Some(config_dir) = settings_file.parent() {
            std::fs::create_dir_all(config_dir)?;
        }
        std::fs::write(settings_file, merge_settings(&current, &import.settings))
            .with_context(|| format!("writing {}", settings_file.display()))?;
    }

    let mut keymap_file = None;
    if !import.keymap.is_empty() {
        let name: String = source
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .chars()
            .filter(|c| c.is_ascii_alphanumeric() || *c == '-')
            .collect();
        let path = keymaps_dir.join(format!("imported-{name}.json"));
        std::fs::create_dir_all(keymaps_dir)?;
        std::fs::write(&path, import.keymap_json())
            .with_context(|| format!("writing {}", path.display()))?;
        keymap_file = Some(path);
    }
    Ok(Applied {
        import,
        keymap_file,
    })
}

/// Set each imported key in the settings text, leaving comments and other keys untouched.
/// Nested objects (`"vim": { ... }`) are merged one level deep, not replaced.
fn merge_settings(settings_text: &str, imported: &serde_json::Map<String, Value>) -> String {
    let mut text = if settings_text.trim().is_empty() {
        "{}".to_string()
    } else {
        settings_text.to_string()
    };
    let mut set = |key_path: &[&str], value: &Value| {
        let (range, replacement) =
            settings::replace_value_in_json_text(&text, key_path, 2, Some(value), None);
        text.replace_range(range, &replacement);
    };
    for (key, value) in imported {
        match value {
            Value::Object(fields) => {
                for (field, value) in fields {
                    set(&[key.as_str(), field.as_str()], value);
                }
            }
            value => set(&[key.as_str()], value),
        }
    }
    text
}

/// `newvim import <file>`: import without opening a window. Returns the process exit code.
pub fn run_cli(args: &[std::ffi::OsString]) -> u8 {
    let [file] = args else {
        eprintln!("usage: newvim import <.vimrc | init.vim | init.lua | init.el | .emacs>");
        return 2;
    };
    let source = Path::new(file);
    let settings_file = paths::settings_file();
    match import_file(source, settings_file, &crate::config::keymaps_dir()) {
        Ok(applied) => {
            print!("{}", applied.report(source, settings_file));
            0
        }
        Err(error) => {
            eprintln!("newvim import: {error:#}");
            1
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn merging_keeps_comments_and_other_keys() {
        let settings = r#"// my settings
{
  // font
  "buffer_font_size": 15,
  "tab_size": 8,
  "vim": {
    "use_smartcase_find": false
  }
}
"#;
        let imported = json!({
            "tab_size": 4,
            "hard_tabs": false,
            "vim": { "use_system_clipboard": "always" }
        });
        let merged = merge_settings(settings, imported.as_object().unwrap());
        assert!(
            merged.contains("// my settings") && merged.contains("// font"),
            "{merged}"
        );
        let parsed: Value = settings::parse_json_with_comments(&merged).unwrap();
        assert_eq!(
            parsed,
            json!({
                "buffer_font_size": 15,
                "tab_size": 4,
                "hard_tabs": false,
                "vim": { "use_smartcase_find": false, "use_system_clipboard": "always" }
            })
        );
    }

    #[test]
    fn importing_a_vimrc_writes_settings_and_a_removable_keymap_file() {
        let dir = std::env::temp_dir().join(format!("newvim-import-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let vimrc = dir.join(".vimrc");
        std::fs::write(
            &vimrc,
            "set number\nlet mapleader = \" \"\nnnoremap <leader>w :w<CR>\nPlug 'x/y'\n",
        )
        .unwrap();
        let settings_file = dir.join("settings.json");
        std::fs::write(
            &settings_file,
            "// keep me\n{\n  \"theme\": \"One Dark\"\n}\n",
        )
        .unwrap();

        let applied = import_file(&vimrc, &settings_file, &dir.join("keymaps")).unwrap();

        let settings_text = std::fs::read_to_string(&settings_file).unwrap();
        assert!(settings_text.starts_with("// keep me"), "{settings_text}");
        let settings: Value = settings::parse_json_with_comments(&settings_text).unwrap();
        assert_eq!(settings["theme"], json!("One Dark"));
        assert_eq!(settings["vim_mode"], json!(true));
        assert_eq!(settings["gutter"], json!({ "line_numbers": true }));

        let keymap_file = applied.keymap_file.clone().unwrap();
        assert_eq!(keymap_file.file_name().unwrap(), "imported-vimrc.json");
        let keymap: Value =
            serde_json::from_str(&std::fs::read_to_string(&keymap_file).unwrap()).unwrap();
        assert_eq!(keymap[0]["bindings"]["space w"], json!("workspace::Save"));

        let report = applied.report(&vimrc, &settings_file);
        assert!(report.contains("line 4: Plug 'x/y'"), "{report}");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_first_import_creates_the_config_directory_and_keeps_the_commented_template() {
        let dir = std::env::temp_dir().join(format!("newvim-import-fresh-{}", std::process::id()));
        let vimrc = dir.join("init.vim");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(&vimrc, "set scrolloff=8\n").unwrap();
        let settings_file = dir.join("config/settings.json");

        import_file(&vimrc, &settings_file, &dir.join("config/keymaps")).unwrap();

        let text = std::fs::read_to_string(&settings_file).unwrap();
        assert!(text.starts_with("// NewVim settings."), "{text}");
        let settings: Value = settings::parse_json_with_comments(&text).unwrap();
        assert_eq!(settings["vertical_scroll_margin"], json!(8));
        assert_eq!(
            settings["vim_mode"],
            json!(true),
            "the template's false is replaced"
        );
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_settings_file_that_cannot_be_read_is_left_alone() {
        let dir = std::env::temp_dir().join(format!("newvim-import-bad-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let vimrc = dir.join(".vimrc");
        std::fs::write(&vimrc, "set number\n").unwrap();
        let settings_file = dir.join("settings.json");
        let not_utf8 = [0xff, 0xfe, b'{', b'}'];
        std::fs::write(&settings_file, not_utf8).unwrap();

        let error = import_file(&vimrc, &settings_file, &dir.join("keymaps"))
            .err()
            .unwrap();

        assert!(error.to_string().contains("reading"), "{error}");
        assert_eq!(std::fs::read(&settings_file).unwrap(), not_utf8);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn unknown_file_kinds_are_refused_before_anything_is_written() {
        let error = import_file(
            Path::new("/tmp/notes.txt"),
            Path::new("/nonexistent/settings.json"),
            Path::new("/nonexistent"),
        )
        .err()
        .unwrap();
        assert!(error.to_string().contains("cannot tell"), "{error}");
    }
}
