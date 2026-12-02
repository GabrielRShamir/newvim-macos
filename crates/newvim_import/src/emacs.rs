//! Emacs Lisp: global key bindings and a few well-known variables and minor modes.
//!
//! Scope is deliberately narrow. Unknown `setq` variables, packages and functions are
//! ignored without a report (an `init.el` is mostly those); a key binding we recognise
//! but cannot translate is always reported.

use crate::{Import, keys};
use serde_json::{Value, json};

#[derive(Debug)]
enum Sexp {
    List(Vec<Sexp>, usize),
    Str(String),
    Sym(String),
}

pub(crate) fn import(text: &str, out: &mut Import) {
    out.set("base_keymap", json!("Emacs"));
    let mut reader = Reader {
        rest: text,
        line: 1,
        depth: 0,
    };
    while let Some(form) = reader.read() {
        walk(&form, out);
    }
}

fn walk(form: &Sexp, out: &mut Import) {
    let Sexp::List(items, line) = form else {
        return;
    };
    if let Some(Sexp::Sym(head)) = items.first() {
        let args = &items[1..];
        let result = match head.as_str() {
            "global-set-key" | "keymap-global-set" | "bind-key" | "bind-key*" => {
                bind(args.first(), args.get(1), head.starts_with("keymap"), out)
            }
            "global-unset-key" | "keymap-global-unset" => {
                unbind(args.first(), head.starts_with("keymap"), out)
            }
            "define-key" | "keymap-set" => match args.first() {
                Some(Sexp::Sym(map))
                    if matches!(map.as_str(), "global-map" | "(current-global-map)") =>
                {
                    bind(args.get(1), args.get(2), head == "keymap-set", out)
                }
                _ => {
                    Err("binding in a mode-specific keymap; NewVim bindings here are global".into())
                }
            },
            "setq" | "setq-default" | "customize-set-variable" | "setopt" => {
                for pair in args.chunks(2) {
                    if let [Sexp::Sym(name), value] = pair {
                        variable(name, value, out);
                    }
                }
                Ok(())
            }
            _ => {
                minor_mode(head, args.first(), out);
                Ok(())
            }
        };
        if let Err(reason) = result {
            out.skip(*line, &render(form), reason);
            return;
        }
    }
    for item in items {
        walk(item, out);
    }
}

fn bind(
    key: Option<&Sexp>,
    command: Option<&Sexp>,
    kbd: bool,
    out: &mut Import,
) -> Result<(), String> {
    let keys = key_of(key, kbd)?;
    let command = match command {
        Some(Sexp::List(quoted, _)) => match quoted.as_slice() {
            [Sexp::Sym(q), Sexp::Sym(name)] if q == "quote" || q == "function" => name.as_str(),
            _ => return Err("the binding runs Lisp code".into()),
        },
        Some(Sexp::Sym(nil)) if nil == "nil" => return unbind(key, kbd, out),
        _ => return Err("the binding runs Lisp code".into()),
    };
    let action = keys::emacs_action(command)
        .ok_or_else(|| format!("no built-in equivalent for the command `{command}`"))?;
    bind_action(keys, action, out);
    Ok(())
}

fn unbind(key: Option<&Sexp>, kbd: bool, out: &mut Import) -> Result<(), String> {
    bind_action(key_of(key, kbd)?, Value::Null, out);
    Ok(())
}

fn bind_action(keys: String, action: Value, out: &mut Import) {
    // The Emacs base keymap binds most keys in the `Editor` context, which is more
    // specific than `Workspace`; bind there too or the base keymap would win.
    let editor_only = action
        .as_str()
        .is_some_and(|name| name.starts_with("editor::"));
    out.bind("Editor", keys.clone(), action.clone());
    if !editor_only {
        out.bind("Workspace", keys, action);
    }
}

fn key_of(key: Option<&Sexp>, kbd: bool) -> Result<String, String> {
    let description = match key {
        Some(Sexp::List(call, _)) => match call.as_slice() {
            [Sexp::Sym(f), Sexp::Str(text)] if f == "kbd" => text.clone(),
            _ => return Err("the key is computed".into()),
        },
        Some(Sexp::Str(text)) if kbd => text.clone(),
        Some(Sexp::Str(text)) => old_style_keys(text),
        _ => return Err("only (kbd \"...\") and string keys are supported".into()),
    };
    keys::emacs_keys(&description)
        .ok_or_else(|| format!("the key `{description}` has no equivalent"))
}

/// `"\C-x\C-s"` and `"\M-g"` (pre-`kbd` notation) as a `kbd` description.
fn old_style_keys(text: &str) -> String {
    let mut chords: Vec<String> = Vec::new();
    let mut rest = text;
    while !rest.is_empty() {
        let mut chord = String::new();
        while let Some(tail) = rest
            .strip_prefix("\\C-")
            .or_else(|| rest.strip_prefix("\\M-"))
        {
            chord.push_str(&rest[1..3]);
            rest = tail;
        }
        let Some(c) = rest.chars().next() else { break };
        rest = &rest[c.len_utf8()..];
        chord.push_str(&if c == ' ' {
            "SPC".to_string()
        } else {
            c.to_string()
        });
        chords.push(chord);
    }
    chords.join(" ")
}

fn variable(name: &str, value: &Sexp, out: &mut Import) {
    let truthy = !matches!(value, Sexp::Sym(s) if s == "nil");
    let number = match value {
        Sexp::Sym(text) => text.parse::<u32>().ok(),
        _ => None,
    };
    match (name, number) {
        ("tab-width" | "standard-indent" | "c-basic-offset", Some(n)) => {
            out.set("tab_size", json!(n))
        }
        ("fill-column", Some(n)) => out.set("preferred_line_length", json!(n)),
        ("scroll-margin", Some(n)) => out.set("vertical_scroll_margin", json!(n.min(99))),
        ("indent-tabs-mode", _) => out.set("hard_tabs", json!(truthy)),
        ("require-final-newline", _) => out.set("ensure_final_newline_on_save", json!(truthy)),
        ("truncate-lines", _) => {
            out.set(
                "soft_wrap",
                json!(if truthy { "none" } else { "editor_width" }),
            );
        }
        ("show-trailing-whitespace", _) if truthy => out.set("show_whitespaces", json!("trailing")),
        _ => {}
    }
}

fn minor_mode(name: &str, argument: Option<&Sexp>, out: &mut Import) {
    // `(some-mode)`, `(some-mode 1)` and `(some-mode t)` enable; 0, -1 and nil disable.
    let on = !matches!(argument, Some(Sexp::Sym(s)) if s == "0" || s == "-1" || s == "nil");
    match name {
        "global-display-line-numbers-mode" | "global-linum-mode" => {
            out.set_nested("gutter", "line_numbers", json!(on));
        }
        "global-hl-line-mode" => {
            out.set(
                "current_line_highlight",
                json!(if on { "all" } else { "none" }),
            );
        }
        "global-visual-line-mode" => {
            out.set("soft_wrap", json!(if on { "editor_width" } else { "none" }));
        }
        "electric-pair-mode" => out.set("use_autoclose", json!(on)),
        "blink-cursor-mode" => out.set("cursor_blink", json!(on)),
        _ => {}
    }
}

fn render(form: &Sexp) -> String {
    match form {
        Sexp::List(items, _) => {
            format!(
                "({})",
                items.iter().map(render).collect::<Vec<_>>().join(" ")
            )
        }
        Sexp::Str(text) => format!("\"{text}\""),
        Sexp::Sym(name) => name.clone(),
    }
}

/// Deeper forms than this end the import: `read` recurses once per level.
const MAX_NESTING: usize = 200;

struct Reader<'a> {
    rest: &'a str,
    line: usize,
    depth: usize,
}

impl Reader<'_> {
    fn advance(&mut self, bytes: usize) {
        self.line += self.rest[..bytes].matches('\n').count();
        self.rest = &self.rest[bytes..];
    }

    fn skip_blank(&mut self) {
        loop {
            let trimmed = self.rest.trim_start();
            self.advance(self.rest.len() - trimmed.len());
            if !self.rest.starts_with(';') {
                return;
            }
            self.advance(self.rest.find('\n').unwrap_or(self.rest.len()));
        }
    }

    /// Read one form. `None` at the end of input, on an unbalanced `)`, or past `MAX_NESTING`.
    fn read(&mut self) -> Option<Sexp> {
        if self.depth > MAX_NESTING {
            return None;
        }
        self.depth += 1;
        let form = self.read_form();
        self.depth -= 1;
        form
    }

    fn read_form(&mut self) -> Option<Sexp> {
        self.skip_blank();
        let line = self.line;
        let first = self.rest.chars().next()?;
        match first {
            '(' | '[' => {
                self.advance(1);
                let mut items = Vec::new();
                loop {
                    self.skip_blank();
                    if self.rest.is_empty() {
                        return Some(Sexp::List(items, line));
                    }
                    if self.rest.starts_with([')', ']']) {
                        self.advance(1);
                        return Some(Sexp::List(items, line));
                    }
                    items.push(self.read()?);
                }
            }
            ')' | ']' => {
                self.advance(1);
                self.read()
            }
            '"' => {
                let body = &self.rest[1..];
                let mut end = body.len();
                let mut escaped = false;
                for (offset, c) in body.char_indices() {
                    match c {
                        '"' if !escaped => {
                            end = offset;
                            break;
                        }
                        '\\' => escaped = !escaped,
                        _ => escaped = false,
                    }
                }
                // Keep backslashes: old-style key strings (`"\C-x"`) need them.
                let text = body[..end].to_string();
                self.advance((end + 2).min(self.rest.len()));
                Some(Sexp::Str(text))
            }
            '\'' | '`' | ',' | '#' if self.rest.len() > 1 => {
                let function = self.rest.starts_with("#'");
                self.advance(if function { 2 } else { 1 });
                if first == '#' && !function {
                    return self.read(); // other reader macros: read what follows
                }
                let quoted = self.read()?;
                let head = if function { "function" } else { "quote" };
                Some(Sexp::List(vec![Sexp::Sym(head.into()), quoted], line))
            }
            _ => {
                let end = self
                    .rest
                    .find(|c: char| {
                        c.is_whitespace() || matches!(c, '(' | ')' | '[' | ']' | '"' | ';')
                    })
                    .unwrap_or(self.rest.len())
                    .max(first.len_utf8());
                let symbol = self.rest[..end].to_string();
                self.advance(end);
                Some(Sexp::Sym(symbol))
            }
        }
    }
}
