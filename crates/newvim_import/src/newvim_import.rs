//! Translate other editors' configuration into NewVim settings and key bindings.
//!
//! Input is read as text and never executed: Lua is scanned for a handful of well-known
//! statement shapes, nothing more. Every line that carried intent we could not translate
//! is returned in [`Import::skipped`] so the user can see exactly what was left behind.

mod emacs;
mod keys;
mod lua;
mod vim;

use serde_json::{Map, Value, json};
use std::path::Path;

#[cfg(test)]
mod tests;

/// The kind of configuration file being imported.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Source {
    /// `.vimrc`, `init.vim`: Vim script.
    Vim,
    /// Neovim `init.lua`.
    Lua,
    /// `init.el`, `.emacs`: Emacs Lisp key bindings and a few variables.
    Emacs,
}

impl Source {
    /// Guess the source from a file name. `None` means "ask the user".
    pub fn detect(path: &Path) -> Option<Source> {
        let name = path.file_name()?.to_str()?.to_ascii_lowercase();
        match name.as_str() {
            ".vimrc" | "_vimrc" | "vimrc" | ".gvimrc" | ".ideavimrc" => Some(Source::Vim),
            ".emacs" | "init.el" | ".emacs.el" => Some(Source::Emacs),
            _ if name.ends_with(".lua") => Some(Source::Lua),
            _ if name.ends_with(".vim") => Some(Source::Vim),
            _ if name.ends_with(".el") => Some(Source::Emacs),
            _ => None,
        }
    }
}

/// A group of key bindings that apply in one context (one entry of a keymap file).
#[derive(Clone, Debug, PartialEq)]
pub struct KeymapSection {
    pub context: String,
    /// Keystrokes to action. The action is a name, `[name, argument]`, or `null` (unbind).
    pub bindings: Map<String, Value>,
}

/// A line that was understood as configuration but has no NewVim equivalent.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Skipped {
    /// 1-based line number in the source file.
    pub line: usize,
    pub text: String,
    pub reason: String,
}

/// The result of an import: what to merge into settings, what to bind, and what was left.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Import {
    pub settings: Map<String, Value>,
    pub keymap: Vec<KeymapSection>,
    pub skipped: Vec<Skipped>,
}

impl Import {
    /// Number of settings and bindings that were translated.
    pub fn translated(&self) -> usize {
        self.settings.len() + self.keymap.iter().map(|s| s.bindings.len()).sum::<usize>()
    }

    /// The settings as a JSON object, ready to merge into the settings file.
    pub fn settings_json(&self) -> String {
        serde_json::to_string_pretty(&self.settings).unwrap_or_default()
    }

    /// The bindings as a complete keymap file.
    pub fn keymap_json(&self) -> String {
        let sections: Vec<Value> = self
            .keymap
            .iter()
            .map(|s| json!({ "context": s.context, "bindings": s.bindings }))
            .collect();
        serde_json::to_string_pretty(&sections).unwrap_or_default()
    }

    /// A plain-text report for the user: what was imported and what was not.
    pub fn report(&self) -> String {
        let mut out = format!(
            "Imported {} settings and {} key bindings.\n",
            self.settings.len(),
            self.keymap.iter().map(|s| s.bindings.len()).sum::<usize>()
        );
        if !self.skipped.is_empty() {
            out.push_str(&format!("\nNot translated ({}):\n", self.skipped.len()));
            for s in &self.skipped {
                out.push_str(&format!(
                    "  line {}: {}\n      {}\n",
                    s.line, s.text, s.reason
                ));
            }
        }
        out
    }

    fn set(&mut self, key: &str, value: Value) {
        self.settings.insert(key.into(), value);
    }

    fn set_nested(&mut self, outer: &str, key: &str, value: Value) {
        let entry = self.settings.entry(outer).or_insert_with(|| json!({}));
        if let Some(map) = entry.as_object_mut() {
            map.insert(key.into(), value);
        }
    }

    fn bind(&mut self, context: &str, keys: String, action: Value) {
        let section = match self.keymap.iter_mut().find(|s| s.context == context) {
            Some(section) => section,
            None => {
                self.keymap.push(KeymapSection {
                    context: context.into(),
                    bindings: Map::new(),
                });
                self.keymap.last_mut().unwrap()
            }
        };
        section.bindings.insert(keys, action);
    }

    fn skip(&mut self, line: usize, text: &str, reason: impl Into<String>) {
        self.skipped.push(Skipped {
            line,
            text: text.trim().into(),
            reason: reason.into(),
        });
    }
}

/// Translate `text` (the contents of a configuration file of kind `source`).
pub fn import(source: Source, text: &str) -> Import {
    let mut out = Import::default();
    // A Vim config only makes sense with Vim mode on. (Emacs sets its base keymap itself.)
    if matches!(source, Source::Vim | Source::Lua) {
        out.set("vim_mode", json!(true));
    }
    match source {
        Source::Vim => vim::import(text, &mut out),
        Source::Lua => lua::import(text, &mut out),
        Source::Emacs => emacs::import(text, &mut out),
    }
    out
}
