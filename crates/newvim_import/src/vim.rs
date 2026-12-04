//! Vim script: `set`, `let mapleader`, and the `map` family. Everything else is reported.

use crate::{Import, keys};
use serde_json::{Value, json};

const ALWAYS_ON: &str = "not needed: NewVim always behaves this way";
const NO_SCRIPTING: &str = "scripting and plugins are not imported";

/// State that carries across statements of one file.
pub(crate) struct State {
    pub leader: String,
    shiftwidth: Option<u32>,
    tabstop: Option<u32>,
}

impl State {
    pub fn new() -> Self {
        State {
            leader: "\\".into(),
            shiftwidth: None,
            tabstop: None,
        }
    }

    /// Settings that depend on more than one option.
    pub fn finish(self, out: &mut Import) {
        // Vim indents by `shiftwidth` (0 means "use tabstop"); NewVim has one `tab_size`.
        if let Some(size) = self.shiftwidth.filter(|sw| *sw > 0).or(self.tabstop) {
            out.set("tab_size", json!(size));
        }
    }
}

/// An option value: `set number` / `set nonumber` is `Bool`, `set ts=4` is `Str`.
pub(crate) enum Opt {
    Bool(bool),
    Str(String),
}

pub(crate) fn import(text: &str, out: &mut Import) {
    let mut state = State::new();
    // When inside a function, augroup or embedded script: the predicate that ends it.
    let mut block_end: Option<Box<dyn Fn(&str) -> bool>> = None;
    for (index, raw) in text.lines().enumerate() {
        let line = raw.trim();
        if let Some(ends) = &block_end {
            if ends(line) {
                block_end = None;
            }
            continue;
        }
        let word = line
            .split_whitespace()
            .next()
            .unwrap_or("")
            .trim_end_matches('!');
        if matches!(word, "function" | "func" | "fun" | "fu") {
            block_end = Some(Box::new(|l| l.starts_with("endf")));
        } else if word.starts_with("aug") && !line.to_ascii_uppercase().ends_with(" END") {
            block_end = Some(Box::new(|l| {
                l.starts_with("aug") && l.to_ascii_uppercase().ends_with(" END")
            }));
        } else if let Some((_, marker)) = line.split_once("<<")
            && !line.contains("map")
        {
            let marker = marker.trim().to_string();
            block_end = Some(Box::new(move |l| l == marker));
        }
        if block_end.is_some() {
            out.skip(index + 1, line, format!("{NO_SCRIPTING} (whole block)"));
            continue;
        }
        statement(index + 1, line, &mut state, out);
    }
    state.finish(out);
}

/// Translate one Vim script statement.
pub(crate) fn statement(line_no: usize, raw: &str, state: &mut State, out: &mut Import) {
    let line = raw.trim().trim_start_matches(':').trim();
    if line.is_empty() || line.starts_with('"') || line.starts_with('\\') {
        return;
    }
    let (command, rest) = line.split_once(char::is_whitespace).unwrap_or((line, ""));
    let rest = rest.trim();
    let result = match command {
        "set" | "se" | "setlocal" | "setl" | "setglobal" | "setg" => {
            let rest = rest.split(" \"").next().unwrap_or(rest); // trailing comment
            for token in rest.split_whitespace() {
                if let Err(reason) = set_token(token, state, out) {
                    out.skip(line_no, &format!("set {token}"), reason);
                }
            }
            Ok(())
        }
        "let" => let_statement(rest, state),
        "else" | "endif" | "en" | "end" | "endi" => Ok(()),
        "if" | "elseif" | "elsei" => {
            Err("condition is not evaluated: every branch was imported".into())
        }
        "syntax" | "syn" | "filetype" | "filet" => Err(ALWAYS_ON.into()),
        "colorscheme" | "colo" => Err("choose a theme with `theme selector: toggle`".into()),
        _ => match map_modes(command) {
            Some(modes) => map_statement(modes, rest, state, out),
            None => Err(NO_SCRIPTING.into()),
        },
    };
    if let Err(reason) = result {
        out.skip(line_no, line, reason);
    }
}

fn set_token(token: &str, state: &mut State, out: &mut Import) -> Result<(), String> {
    if let Some((name, value)) = token.split_once('=') {
        if name.ends_with('-') {
            return Err("removing a value from an option is not supported".into());
        }
        let name = name.trim_end_matches(['+', '^']);
        return option(name, Opt::Str(value.into()), state, out);
    }
    if token.ends_with(['!', '&', '?']) || token.starts_with("inv") {
        return Err("toggling or resetting an option has no meaning in a settings file".into());
    }
    match token.strip_prefix("no") {
        Some(name) => option(name, Opt::Bool(false), state, out),
        None => option(token, Opt::Bool(true), state, out),
    }
}

fn let_statement(rest: &str, state: &mut State) -> Result<(), String> {
    let (name, value) = rest.split_once('=').ok_or(NO_SCRIPTING)?;
    if !matches!(name.trim(), "mapleader" | "g:mapleader") {
        return Err(if name.trim().ends_with("maplocalleader") {
            "there is no local leader; bind the keys directly".into()
        } else {
            NO_SCRIPTING.into()
        });
    }
    let value = value.trim().trim_matches(['"', '\'']);
    state.leader = if value.eq_ignore_ascii_case("\\<space>") {
        " ".into()
    } else {
        value.into()
    };
    Ok(())
}

/// The modes a mapping command applies to: `nnoremap` is `"n"`, `map` is `" "` (normal,
/// visual and operator-pending). `None` if `command` is not a mapping command.
fn map_modes(command: &str) -> Option<&'static str> {
    Some(match command {
        "map" | "noremap" | "no" | "nor" | "nore" => " ",
        "map!" | "noremap!" | "no!" => "i",
        "nmap" | "nm" | "nnoremap" | "nn" | "nno" | "nnor" | "nnore" => "n",
        "vmap" | "vm" | "vnoremap" | "vn" | "vno" | "vnor" | "vnore" => "v",
        "xmap" | "xm" | "xnoremap" | "xn" | "xno" | "xnor" | "xnore" => "x",
        "imap" | "im" | "inoremap" | "ino" | "inor" | "inore" => "i",
        "omap" | "om" | "onoremap" | "ono" | "onor" | "onore" => "o",
        "cmap" | "cm" | "cnoremap" | "cno" | "cnor" | "cnore" => "c",
        "tmap" | "tma" | "tnoremap" | "tno" | "tnor" | "tnore" => "t",
        "smap" | "snoremap" | "snor" | "snore" => "s",
        "lmap" | "lm" | "lnoremap" | "ln" => "l",
        _ => return None,
    })
}

fn map_statement(modes: &str, rest: &str, state: &State, out: &mut Import) -> Result<(), String> {
    let mut rest = rest;
    while rest.starts_with('<') {
        let Some(end) = rest.find('>') else { break };
        match rest[..=end].to_ascii_lowercase().as_str() {
            "<expr>" => return Err("expression mappings run Vim script".into()),
            "<silent>" | "<buffer>" | "<nowait>" | "<unique>" | "<script>" | "<special>" => {
                rest = rest[end + 1..].trim_start();
            }
            _ => break,
        }
    }
    let (lhs, rhs) = rest
        .split_once(char::is_whitespace)
        .ok_or("mapping has no right-hand side (listing mappings is not imported)")?;
    map(modes, lhs, rhs, state, out)
}

/// Bind `lhs` to the translation of `rhs` in each of `modes`.
pub(crate) fn map(
    modes: &str,
    lhs: &str,
    rhs: &str,
    state: &State,
    out: &mut Import,
) -> Result<(), String> {
    let mut contexts: Vec<&str> = Vec::new();
    for mode in modes.chars() {
        let context = match mode {
            ' ' => "VimControl && !menu",
            'n' => "vim_mode == normal && !menu",
            'v' | 'x' => "vim_mode == visual && !menu",
            'i' => "vim_mode == insert",
            'o' => "vim_mode == operator",
            'c' => return Err("command-line mode mappings are not supported".into()),
            't' => return Err("terminal mode mappings are not supported".into()),
            other => return Err(format!("mode '{other}' mappings are not supported")),
        };
        if !contexts.contains(&context) {
            contexts.push(context);
        }
    }
    let keys = keys::vim_keys(lhs, &state.leader)
        .ok_or_else(|| format!("the key {lhs} has no equivalent"))?;
    let action = rhs_action(rhs.trim(), modes == "i", &state.leader)?;
    for context in contexts {
        out.bind(context, keys.clone(), action.clone());
    }
    Ok(())
}

fn rhs_action(rhs: &str, insert_only: bool, leader: &str) -> Result<Value, String> {
    let lower = rhs.to_ascii_lowercase();
    if lower == "<nop>" {
        return Ok(Value::Null);
    }
    if insert_only && lower == "<esc>" {
        return Ok(json!("vim::NormalBefore"));
    }
    let ex = if lower.starts_with("<cmd>") {
        Some(&rhs[5..])
    } else {
        rhs.strip_prefix(':')
    };
    if let Some(ex) = ex {
        if !ex.to_ascii_lowercase().ends_with("<cr>") {
            return Err("mapping leaves the command line open for typing".into());
        }
        let mut command = &ex[..ex.len() - 4];
        if command.to_ascii_lowercase().starts_with("<c-u>") {
            command = &command[5..];
        }
        return keys::ex_action(command)
            .ok_or_else(|| format!("no built-in equivalent for :{}", command.trim()));
    }
    if lower.contains("<plug>") || lower.contains("<sid>") {
        return Err("mapping calls into a plugin".into());
    }
    if lower.contains("<cmd>") || (rhs.contains(':') && lower.contains("<cr>")) {
        return Err("only mappings that are exactly one `:command<CR>` are translated".into());
    }
    let keys = keys::vim_keys(rhs, leader).ok_or("the right-hand side has no equivalent")?;
    Ok(json!(["workspace::SendKeystrokes", keys]))
}

/// Translate one option. `Err` is the reason it was not translated.
pub(crate) fn option(
    name: &str,
    value: Opt,
    state: &mut State,
    out: &mut Import,
) -> Result<(), String> {
    let (flag, text) = match &value {
        Opt::Bool(flag) => (Some(*flag), ""),
        Opt::Str(text) => (None, text.as_str()),
    };
    let number = || {
        text.parse::<u32>()
            .map_err(|_| format!("expected a number, found '{text}'"))
    };
    let switch = || flag.ok_or_else(|| "expected an on/off option".to_string());
    match name {
        "number" | "nu" => out.set_nested("gutter", "line_numbers", json!(switch()?)),
        "relativenumber" | "rnu" => {
            let mode = if switch()? { "enabled" } else { "disabled" };
            out.set("relative_line_numbers", json!(mode));
        }
        "tabstop" | "ts" => state.tabstop = Some(number()?),
        "shiftwidth" | "sw" => state.shiftwidth = Some(number()?),
        "softtabstop" | "sts" => return Err("covered by `tab_size`".into()),
        "expandtab" | "et" => out.set("hard_tabs", json!(!switch()?)),
        "wrap" => out.set(
            "soft_wrap",
            json!(if switch()? { "editor_width" } else { "none" }),
        ),
        "textwidth" | "tw" => out.set("preferred_line_length", json!(number()?)),
        "colorcolumn" | "cc" => {
            let columns: Vec<u32> = text.split(',').filter_map(|c| c.parse().ok()).collect();
            if columns.is_empty() {
                return Err("only absolute columns are supported".into());
            }
            out.set("wrap_guides", json!(columns));
        }
        "scrolloff" | "so" => out.set("vertical_scroll_margin", json!(number()?.min(99))),
        "sidescrolloff" | "siso" => out.set("horizontal_scroll_margin", json!(number()?.min(99))),
        "cursorline" | "cul" => {
            out.set(
                "current_line_highlight",
                json!(if switch()? { "all" } else { "none" }),
            );
        }
        "smartcase" | "scs" => {
            let on = switch()?;
            out.set("use_smartcase_search", json!(on));
            out.set_nested("vim", "use_smartcase_find", json!(on));
        }
        "ignorecase" | "ic" => {
            return Err("search already ignores case unless you turn on case sensitivity".into());
        }
        "wrapscan" | "ws" => out.set("search_wrap", json!(switch()?)),
        "clipboard" | "cb" => {
            if !text.contains("unnamed") {
                return Err("only unnamed/unnamedplus are supported".into());
            }
            out.set_nested("vim", "use_system_clipboard", json!("always"));
        }
        "list" => out.set(
            "show_whitespaces",
            json!(if switch()? { "all" } else { "selection" }),
        ),
        "splitright" | "spr" => {
            let side = if switch()? { "right" } else { "left" };
            out.set("pane_split_direction_vertical", json!(side));
        }
        "splitbelow" | "sb" => {
            let side = if switch()? { "down" } else { "up" };
            out.set("pane_split_direction_horizontal", json!(side));
        }
        "autowrite" | "aw" | "autowriteall" | "awa" => {
            out.set(
                "autosave",
                json!(if switch()? { "on_focus_change" } else { "off" }),
            );
        }
        "fixendofline" | "fixeol" => out.set("ensure_final_newline_on_save", json!(switch()?)),
        "guifont" | "gfn" => {
            let (family, size) = text.split_once(":h").unwrap_or((text, ""));
            out.set(
                "buffer_font_family",
                json!(family.replace("\\ ", " ").replace('_', " ")),
            );
            if let Ok(size) = size.parse::<f32>() {
                out.set("buffer_font_size", json!(size));
            }
        }
        "compatible" | "cp" | "hlsearch" | "hls" | "incsearch" | "is" | "hidden" | "hid"
        | "showcmd" | "sc" | "ruler" | "ru" | "wildmenu" | "wmnu" | "termguicolors" | "tgc"
        | "autoindent" | "ai" | "smartindent" | "si" | "smarttab" | "sta" | "autoread" | "ar"
        | "mouse" | "encoding" | "enc" | "fileencoding" | "fenc" | "backspace" | "bs"
        | "ttyfast" | "tf" | "lazyredraw" | "lz" | "laststatus" | "ls" | "showmode" | "smd"
        | "showmatch" | "sm" | "undofile" | "udf" | "swapfile" | "swf" | "backup" | "bk"
        | "writebackup" | "wb" | "signcolumn" | "scl" | "linebreak" | "lbr" | "breakindent"
        | "bri" | "title" | "errorbells" | "eb" | "visualbell" | "vb" | "history" | "hi" => {
            return Err(ALWAYS_ON.into());
        }
        _ => return Err(format!("no equivalent for the '{name}' option")),
    }
    Ok(())
}
