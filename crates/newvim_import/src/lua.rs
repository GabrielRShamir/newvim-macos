//! Neovim `init.lua`. The file is scanned, never run: only literal `vim.opt.x = value`,
//! `vim.g.mapleader = "..."`, `vim.keymap.set(...)`, `vim.api.nvim_set_keymap(...)` and
//! `vim.cmd("...")` statements are translated. Anything computed is reported instead.

use crate::{
    Import,
    vim::{self, Opt, State},
};
use std::collections::HashMap;

/// What a local name stands for, after `local map = vim.keymap.set` and friends.
#[derive(Clone, Copy, PartialEq)]
enum Target {
    Options,
    Globals,
    KeymapSet,
    NvimSetKeymap,
    Cmd,
}

#[derive(Debug, PartialEq)]
enum Arg {
    Str(String),
    List(Vec<Arg>),
    Bool(bool),
    Number(String),
    /// A function, variable or expression: something only running the file could resolve.
    Other,
}

pub(crate) fn import(text: &str, out: &mut Import) {
    let mut state = State::new();
    let mut names: HashMap<String, Target> = HashMap::from([
        ("vim.opt".into(), Target::Options),
        ("vim.o".into(), Target::Options),
        ("vim.wo".into(), Target::Options),
        ("vim.bo".into(), Target::Options),
        ("vim.opt_local".into(), Target::Options),
        ("vim.opt_global".into(), Target::Options),
        ("vim.g".into(), Target::Globals),
        ("vim.keymap.set".into(), Target::KeymapSet),
        ("vim.api.nvim_set_keymap".into(), Target::NvimSetKeymap),
        ("vim.cmd".into(), Target::Cmd),
    ]);

    let lines: Vec<&str> = text.lines().collect();
    let mut index = 0;
    while index < lines.len() {
        let line_no = index + 1;
        let mut statement = strip_comment(lines[index]).trim().to_string();
        index += 1;
        // Join a call that spans lines, e.g. a `vim.keymap.set(` with one argument per line.
        while depth(&statement) > 0 && index < lines.len() && index < line_no + 40 {
            statement.push('\n');
            statement.push_str(strip_comment(lines[index]).trim());
            index += 1;
        }
        if statement.is_empty() {
            continue;
        }
        if let Some(rest) = statement.strip_prefix("local ")
            && let Some((name, value)) = rest.split_once('=')
            && let Some(target) = names.get(value.trim()).copied()
        {
            names.insert(name.trim().to_string(), target);
            continue;
        }
        match translate(&statement, line_no, &names, &mut state, out) {
            Some(Ok(())) => {}
            Some(Err(reason)) => out.skip(line_no, &statement, reason),
            // Not a statement we recognise. Report it only if it clearly was configuration;
            // control flow, tables and plugin specs would otherwise drown the report.
            None if statement.contains("vim.") || statement.starts_with("require") => {
                out.skip(
                    line_no,
                    &statement,
                    "scripting and plugins are not imported",
                );
            }
            None => {}
        }
    }
    state.finish(out);
}

/// `Some` if `statement` is one of the shapes we translate (even if translation failed).
fn translate(
    statement: &str,
    line_no: usize,
    names: &HashMap<String, Target>,
    state: &mut State,
    out: &mut Import,
) -> Option<Result<(), String>> {
    // Longest name first so `vim.opt_local.x` is not read as `vim.opt` + `_local.x`.
    let mut known: Vec<(&String, &Target)> = names.iter().collect();
    known.sort_by_key(|(name, _)| std::cmp::Reverse(name.len()));
    for (name, target) in known {
        let Some(rest) = statement.strip_prefix(name.as_str()) else {
            continue;
        };
        match target {
            Target::Options | Target::Globals => {
                let Some(rest) = rest.strip_prefix('.') else {
                    continue;
                };
                let (field, value) = if let Some((field, value)) = rest.split_once('=') {
                    (
                        field.trim(),
                        parse_args(value).into_iter().next().unwrap_or(Arg::Other),
                    )
                } else if let Some((field, call)) = rest.split_once(':') {
                    // vim.opt.clipboard:append("unnamedplus")
                    let args = call
                        .split_once('(')
                        .map(|(_, a)| parse_args(a))
                        .unwrap_or_default();
                    (field.trim(), args.into_iter().next().unwrap_or(Arg::Other))
                } else {
                    continue;
                };
                if !field.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
                    continue;
                }
                return Some(if *target == Target::Globals {
                    global(field, value, state)
                } else {
                    option(field, value, state, out)
                });
            }
            Target::KeymapSet | Target::NvimSetKeymap | Target::Cmd => {
                let rest = rest.trim_start();
                let args = if let Some(args) = rest.strip_prefix('(') {
                    parse_args(args)
                } else if rest.starts_with(['"', '\'', '[']) {
                    parse_args(rest) // `vim.cmd "set number"`, `vim.cmd [[...]]`
                } else {
                    continue;
                };
                return Some(if *target == Target::Cmd {
                    command(args, line_no, state, out)
                } else {
                    keymap(args, state, out)
                });
            }
        }
    }
    None
}

fn global(field: &str, value: Arg, state: &mut State) -> Result<(), String> {
    match (field, value) {
        ("mapleader", Arg::Str(leader)) => {
            state.leader = leader;
            Ok(())
        }
        ("maplocalleader", _) => Err("there is no local leader; bind the keys directly".into()),
        _ => Err("plugin and global variables are not imported".into()),
    }
}

fn option(field: &str, value: Arg, state: &mut State, out: &mut Import) -> Result<(), String> {
    let value = match value {
        Arg::Bool(flag) => Opt::Bool(flag),
        Arg::Str(text) | Arg::Number(text) => Opt::Str(text),
        Arg::List(items) => {
            let items: Option<Vec<String>> = items
                .into_iter()
                .map(|item| match item {
                    Arg::Str(text) | Arg::Number(text) => Some(text),
                    _ => None,
                })
                .collect();
            Opt::Str(items.ok_or("the value is computed")?.join(","))
        }
        Arg::Other => return Err("the value is computed, not written out".into()),
    };
    vim::option(field, value, state, out)
}

fn keymap(args: Vec<Arg>, state: &State, out: &mut Import) -> Result<(), String> {
    let mut args = args.into_iter();
    let modes = match args.next() {
        Some(Arg::Str(mode)) => mode,
        Some(Arg::List(modes)) => modes
            .into_iter()
            .map(|mode| match mode {
                Arg::Str(mode) => Ok(mode),
                _ => Err("the mode is computed"),
            })
            .collect::<Result<String, _>>()?,
        _ => return Err("the mode is computed".into()),
    };
    // Neovim spells "normal, visual and operator-pending" as the empty string.
    let modes = if modes.is_empty() {
        " ".to_string()
    } else {
        modes
    };
    let Some(Arg::Str(lhs)) = args.next() else {
        return Err("the key is computed".into());
    };
    let Some(Arg::Str(rhs)) = args.next() else {
        return Err("the mapping calls a Lua function".into());
    };
    vim::map(&modes, &lhs, &rhs, state, out)
}

fn command(
    args: Vec<Arg>,
    line_no: usize,
    state: &mut State,
    out: &mut Import,
) -> Result<(), String> {
    let Some(Arg::Str(script)) = args.into_iter().next() else {
        return Err("the command is computed".into());
    };
    for statement in script.split(['\n', '|']) {
        vim::statement(line_no, statement, state, out);
    }
    Ok(())
}

/// Parse a Lua argument list up to its closing parenthesis (or the end of the text).
fn parse_args(text: &str) -> Vec<Arg> {
    let mut parser = Parser {
        rest: text,
        depth: 0,
    };
    let mut args = Vec::new();
    loop {
        parser.skip_space();
        if parser.rest.is_empty() || parser.rest.starts_with([')', '}']) {
            return args;
        }
        args.push(parser.value());
        parser.skip_space();
        if !parser.eat(',') {
            return args;
        }
    }
}

/// Deeper tables than this are cut short: `value` recurses once per level.
const MAX_NESTING: usize = 200;

struct Parser<'a> {
    rest: &'a str,
    depth: usize,
}

impl Parser<'_> {
    fn skip_space(&mut self) {
        self.rest = self.rest.trim_start();
    }

    fn eat(&mut self, c: char) -> bool {
        let found = self.rest.starts_with(c);
        if found {
            self.rest = &self.rest[c.len_utf8()..];
        }
        found
    }

    fn value(&mut self) -> Arg {
        self.skip_space();
        if let Some(body) = self.rest.strip_prefix("[[") {
            let end = body.find("]]").unwrap_or(body.len());
            self.rest = body.get(end + 2..).unwrap_or("");
            return Arg::Str(body[..end].to_string());
        }
        if let Some(quote) = self.rest.chars().next().filter(|c| matches!(c, '"' | '\'')) {
            return self.string(quote);
        }
        if self.eat('{') {
            let mut items = Vec::new();
            self.depth += 1;
            loop {
                self.skip_space();
                let before = self.rest.len();
                if self.rest.is_empty() || self.eat('}') || self.depth > MAX_NESTING {
                    break;
                }
                items.push(self.value());
                self.skip_space();
                self.eat(',');
                // A stray `)` is not a value: nothing was consumed, so stop rather than loop.
                if self.rest.len() == before {
                    break;
                }
            }
            self.depth -= 1;
            return Arg::List(items);
        }
        // A bare word or expression: read to the next top-level `,`, `)` or `}`.
        let mut nesting = 0usize;
        let mut end = self.rest.len();
        for (offset, c) in self.rest.char_indices() {
            match c {
                '(' | '{' | '[' => nesting += 1,
                ')' | '}' | ']' if nesting > 0 => nesting -= 1,
                ')' | '}' | ',' if nesting == 0 => {
                    end = offset;
                    break;
                }
                _ => {}
            }
        }
        let word = self.rest[..end].trim();
        self.rest = &self.rest[end..];
        match word {
            "true" => Arg::Bool(true),
            "false" => Arg::Bool(false),
            _ if word.parse::<f64>().is_ok() => Arg::Number(word.to_string()),
            _ => Arg::Other,
        }
    }

    fn string(&mut self, quote: char) -> Arg {
        let mut text = String::new();
        let mut chars = self.rest[1..].char_indices();
        while let Some((offset, c)) = chars.next() {
            if c == quote {
                self.rest = &self.rest[offset + 2..];
                return Arg::Str(text);
            }
            if c == '\\' {
                match chars.next() {
                    Some((_, 'n')) => text.push('\n'),
                    Some((_, 't')) => text.push('\t'),
                    Some((_, escaped)) => text.push(escaped),
                    None => {}
                }
            } else {
                text.push(c);
            }
        }
        self.rest = "";
        Arg::Str(text)
    }
}

/// Remove a trailing `-- comment`, leaving `--` inside string literals alone.
fn strip_comment(line: &str) -> &str {
    let mut quote: Option<char> = None;
    let mut previous = '\0';
    for (offset, c) in line.char_indices() {
        match quote {
            Some(q) if c == q && previous != '\\' => quote = None,
            Some(_) => {}
            None if matches!(c, '"' | '\'') => quote = Some(c),
            None if c == '-' && line[offset..].starts_with("--") => return &line[..offset],
            None => {}
        }
        previous = c;
    }
    line
}

/// How many brackets `text` leaves open (0 when the statement is complete).
fn depth(text: &str) -> i32 {
    let mut depth = 0;
    let mut quote: Option<char> = None;
    let mut previous = '\0';
    for c in text.chars() {
        match quote {
            Some(q) if c == q && previous != '\\' => quote = None,
            Some(_) => {}
            None if matches!(c, '"' | '\'') => quote = Some(c),
            None if matches!(c, '(' | '{') => depth += 1,
            None if matches!(c, ')' | '}') => depth -= 1,
            None => {}
        }
        previous = c;
    }
    // An open `[[` long string also continues on the next line.
    depth + (text.matches("[[").count() as i32 - text.matches("]]").count() as i32).max(0)
}
