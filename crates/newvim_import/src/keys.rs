//! Key notation conversion and the command tables shared by the importers.

use serde_json::{Value, json};

/// Convert Vim key notation (`<C-w>h`, `<leader>ff`, `jk`) to NewVim keystrokes
/// (`ctrl-w h`, `space f f`, `j k`). `None` if a key has no equivalent (`<Plug>`, `<SID>`).
pub fn vim_keys(notation: &str, leader: &str) -> Option<String> {
    let mut out: Vec<String> = Vec::new();
    let mut rest = notation;
    while let Some(c) = rest.chars().next() {
        if c == '<'
            && let Some(end) = rest.find('>')
            && end > 1
        {
            let name = &rest[1..end];
            rest = &rest[end + 1..];
            if name.eq_ignore_ascii_case("leader") {
                out.push(vim_keys(leader, "\\")?);
            } else {
                out.push(vim_special(name)?);
            }
            continue;
        }
        out.push(plain_key(c));
        rest = &rest[c.len_utf8()..];
    }
    (!out.is_empty()).then(|| out.join(" "))
}

fn plain_key(c: char) -> String {
    match c {
        ' ' => "space".into(),
        c if c.is_ascii_uppercase() => format!("shift-{}", c.to_ascii_lowercase()),
        c => c.to_string(),
    }
}

/// The inside of a `<...>` Vim key: `C-w`, `S-Tab`, `Esc`, `F5`.
fn vim_special(name: &str) -> Option<String> {
    let mut mods = String::new();
    let mut key = name;
    while key.len() > 2 && key.as_bytes()[1] == b'-' {
        mods.push_str(match key.as_bytes()[0].to_ascii_uppercase() {
            b'C' => "ctrl-",
            b'S' => "shift-",
            b'M' | b'A' => "alt-",
            b'D' => "cmd-",
            _ => return None,
        });
        key = &key[2..];
    }
    let lower = key.to_ascii_lowercase();
    let key = match lower.as_str() {
        "esc" => "escape",
        "cr" | "return" | "enter" => "enter",
        "bs" => "backspace",
        "del" => "delete",
        "bar" => "|",
        "lt" => "<",
        "bslash" => "\\",
        "tab" | "space" | "up" | "down" | "left" | "right" | "home" | "end" | "pageup"
        | "pagedown" | "insert" => lower.as_str(),
        f if f.starts_with('f') && f[1..].parse::<u8>().is_ok() => f,
        k if k.chars().count() == 1 => {
            // `<S-x>` and `<C-X>`: the letter itself is case-insensitive under a modifier.
            return Some(format!("{mods}{k}"));
        }
        _ => return None,
    };
    Some(format!("{mods}{key}"))
}

/// Convert an Emacs key description (`C-x C-s`, `M-<f5>`, `s-p`) to NewVim keystrokes.
pub fn emacs_keys(description: &str) -> Option<String> {
    let chords: Option<Vec<String>> = description.split_whitespace().map(emacs_chord).collect();
    chords.filter(|c| !c.is_empty()).map(|c| c.join(" "))
}

fn emacs_chord(chord: &str) -> Option<String> {
    let mut mods = String::new();
    let mut key = chord;
    while key.len() > 2 && key.as_bytes()[1] == b'-' {
        mods.push_str(match key.as_bytes()[0] {
            b'C' => "ctrl-",
            b'M' => "alt-",
            b'S' => "shift-",
            b's' => "cmd-",
            _ => return None, // hyper, and anything else we cannot type
        });
        key = &key[2..];
    }
    let key = key
        .strip_prefix('<')
        .and_then(|k| k.strip_suffix('>'))
        .unwrap_or(key);
    let key = match key {
        "RET" | "return" => "enter".to_string(),
        "TAB" | "tab" => "tab".to_string(),
        "SPC" => "space".to_string(),
        "DEL" | "backspace" => "backspace".to_string(),
        "ESC" | "escape" => "escape".to_string(),
        "delete" | "deletechar" => "delete".to_string(),
        "next" => "pagedown".to_string(),
        "prior" => "pageup".to_string(),
        "up" | "down" | "left" | "right" | "home" | "end" => key.to_string(),
        f if f.starts_with('f') && f[1..].parse::<u8>().is_ok() => f.to_string(),
        k if k.chars().count() == 1 => plain_key(k.chars().next()?),
        _ => return None,
    };
    Some(format!("{mods}{key}"))
}

/// Ex commands with a built-in equivalent: `(required prefix, optional rest, action)`,
/// matched the way Vim abbreviates (`w`, `wr`, `write`).
const EX_COMMANDS: &[(&str, &str, &str)] = &[
    ("w", "rite", "workspace::Save"),
    ("up", "date", "workspace::Save"),
    ("wa", "ll", "workspace::SaveAll"),
    ("q", "uit", "pane::CloseActiveItem"),
    ("clo", "se", "pane::CloseActiveItem"),
    ("bd", "elete", "pane::CloseActiveItem"),
    ("tabc", "lose", "pane::CloseActiveItem"),
    ("qa", "ll", "workspace::CloseAllItemsAndPanes"),
    ("bn", "ext", "pane::ActivateNextItem"),
    ("tabn", "ext", "pane::ActivateNextItem"),
    ("bp", "revious", "pane::ActivatePreviousItem"),
    ("bN", "ext", "pane::ActivatePreviousItem"),
    ("tabp", "revious", "pane::ActivatePreviousItem"),
    ("tabN", "ext", "pane::ActivatePreviousItem"),
    ("sp", "lit", "pane::SplitHorizontal"),
    ("vs", "plit", "pane::SplitVertical"),
    ("new", "", "workspace::NewFileSplitHorizontal"),
    ("ene", "w", "workspace::NewFile"),
    ("tabnew", "", "workspace::NewFile"),
    ("tabe", "dit", "workspace::NewFile"),
    ("on", "ly", "workspace::CloseInactiveTabsAndPanes"),
    ("noh", "lsearch", "buffer_search::Dismiss"),
    ("cn", "ext", "editor::GoToDiagnostic"),
    ("cp", "revious", "editor::GoToPreviousDiagnostic"),
    ("j", "oin", "editor::JoinLines"),
];

/// Commands from popular Vim plugins that NewVim covers out of the box.
const PLUGIN_COMMANDS: &[(&str, &str)] = &[
    ("Telescope find_files", "file_finder::Toggle"),
    ("Telescope git_files", "file_finder::Toggle"),
    ("Files", "file_finder::Toggle"),
    ("GFiles", "file_finder::Toggle"),
    ("FZF", "file_finder::Toggle"),
    ("CtrlP", "file_finder::Toggle"),
    ("Telescope live_grep", "pane::DeploySearch"),
    ("Telescope grep_string", "pane::DeploySearch"),
    ("Rg", "pane::DeploySearch"),
    ("Ag", "pane::DeploySearch"),
    ("Telescope commands", "command_palette::Toggle"),
    ("Commands", "command_palette::Toggle"),
    (
        "Telescope current_buffer_fuzzy_find",
        "buffer_search::Deploy",
    ),
];

/// The action for an ex command line such as `w`, `wq`, `Telescope find_files`.
pub fn ex_action(command: &str) -> Option<Value> {
    let command = command.trim().trim_end_matches('!');
    if let Some((_, action)) = PLUGIN_COMMANDS.iter().find(|(c, _)| *c == command) {
        return Some(json!(action));
    }
    if matches!(command, "wq" | "x" | "xit" | "exi" | "exit") {
        return Some(json!(["pane::CloseActiveItem", { "save_intent": "save" }]));
    }
    EX_COMMANDS
        .iter()
        .find(|(short, rest, _)| {
            command
                .strip_prefix(short)
                .is_some_and(|tail| rest.starts_with(tail))
        })
        .map(|(_, _, action)| json!(action))
}

/// Emacs commands with a built-in equivalent.
const EMACS_COMMANDS: &[(&str, &str)] = &[
    ("save-buffer", "workspace::Save"),
    ("write-file", "workspace::SaveAs"),
    ("save-some-buffers", "workspace::SaveAll"),
    ("find-file", "file_finder::Toggle"),
    ("project-find-file", "file_finder::Toggle"),
    ("projectile-find-file", "file_finder::Toggle"),
    ("counsel-find-file", "file_finder::Toggle"),
    ("execute-extended-command", "command_palette::Toggle"),
    ("counsel-M-x", "command_palette::Toggle"),
    ("helm-M-x", "command_palette::Toggle"),
    ("kill-buffer", "pane::CloseActiveItem"),
    ("kill-this-buffer", "pane::CloseActiveItem"),
    ("kill-current-buffer", "pane::CloseActiveItem"),
    ("delete-window", "pane::CloseActiveItem"),
    ("delete-other-windows", "pane::CloseOtherItems"),
    ("split-window-below", "pane::SplitDown"),
    ("split-window-right", "pane::SplitRight"),
    ("other-window", "workspace::ActivateNextPane"),
    ("next-buffer", "pane::ActivateNextItem"),
    ("previous-buffer", "pane::ActivatePreviousItem"),
    ("goto-line", "go_to_line::Toggle"),
    ("isearch-forward", "buffer_search::Deploy"),
    ("isearch-backward", "buffer_search::Deploy"),
    ("swiper", "buffer_search::Deploy"),
    ("query-replace", "buffer_search::DeployReplace"),
    ("project-find-regexp", "pane::DeploySearch"),
    ("rgrep", "pane::DeploySearch"),
    ("counsel-rg", "pane::DeploySearch"),
    ("undo", "editor::Undo"),
    ("undo-redo", "editor::Redo"),
    ("redo", "editor::Redo"),
    ("kill-line", "editor::KillRingCut"),
    ("kill-region", "editor::Cut"),
    ("kill-ring-save", "editor::Copy"),
    ("yank", "editor::KillRingYank"),
    ("set-mark-command", "editor::SetMark"),
    ("exchange-point-and-mark", "editor::SwapSelectionEnds"),
    ("mark-whole-buffer", "editor::SelectAll"),
    ("forward-char", "editor::MoveRight"),
    ("backward-char", "editor::MoveLeft"),
    ("next-line", "editor::MoveDown"),
    ("previous-line", "editor::MoveUp"),
    ("forward-word", "editor::MoveToNextWordEnd"),
    ("backward-word", "editor::MoveToPreviousWordStart"),
    ("backward-kill-word", "editor::DeleteToPreviousWordStart"),
    ("delete-char", "editor::Delete"),
    ("beginning-of-buffer", "editor::MoveToBeginning"),
    ("end-of-buffer", "editor::MoveToEnd"),
    ("backward-paragraph", "editor::MoveToStartOfParagraph"),
    ("forward-paragraph", "editor::MoveToEndOfParagraph"),
    ("scroll-up-command", "editor::MovePageDown"),
    ("scroll-down-command", "editor::MovePageUp"),
    ("recenter-top-bottom", "editor::ScrollCursorCenterTopBottom"),
    ("upcase-word", "editor::ConvertToUpperCase"),
    ("downcase-word", "editor::ConvertToLowerCase"),
    ("capitalize-word", "editor::ConvertToUpperCamelCase"),
    ("transpose-chars", "editor::Transpose"),
    ("join-line", "editor::JoinLines"),
    ("delete-indentation", "editor::JoinLines"),
    ("fill-paragraph", "editor::Rewrap"),
    ("comment-line", "editor::ToggleComments"),
    ("comment-dwim", "editor::ToggleComments"),
    ("comment-or-uncomment-region", "editor::ToggleComments"),
    ("xref-find-definitions", "editor::GoToDefinition"),
    ("xref-find-references", "editor::FindAllReferences"),
    ("xref-pop-marker-stack", "pane::GoBack"),
    ("xref-go-back", "pane::GoBack"),
    ("keyboard-quit", "editor::Cancel"),
    ("newline", "editor::Newline"),
    ("indent-for-tab-command", "editor::Tab"),
    ("duplicate-line", "editor::DuplicateLineDown"),
    ("toggle-frame-fullscreen", "newvim::ToggleFullScreen"),
    ("text-scale-increase", "newvim::IncreaseBufferFontSize"),
    ("text-scale-decrease", "newvim::DecreaseBufferFontSize"),
];

/// The action for an Emacs command name.
pub fn emacs_action(command: &str) -> Option<Value> {
    EMACS_COMMANDS
        .iter()
        .find(|(c, _)| *c == command)
        .map(|(_, action)| json!(action))
}

/// Every action name the tables can produce. Tests check them against the shipped keymaps.
#[cfg(test)]
pub fn all_actions() -> Vec<&'static str> {
    let mut actions: Vec<&str> = EX_COMMANDS.iter().map(|c| c.2).collect();
    actions.extend(PLUGIN_COMMANDS.iter().map(|c| c.1));
    actions.extend(EMACS_COMMANDS.iter().map(|c| c.1));
    actions.extend(["workspace::SendKeystrokes", "vim::NormalBefore"]);
    actions.sort_unstable();
    actions.dedup();
    actions
}
