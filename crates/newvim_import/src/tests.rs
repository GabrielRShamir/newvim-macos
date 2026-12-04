use super::*;
use serde_json::json;

fn binding<'a>(import: &'a Import, context: &str, keys: &str) -> Option<&'a Value> {
    import
        .keymap
        .iter()
        .find(|s| s.context == context)?
        .bindings
        .get(keys)
}

const NORMAL: &str = "vim_mode == normal && !menu";
const INSERT: &str = "vim_mode == insert";

#[test]
fn detects_source_from_file_name() {
    assert_eq!(
        Source::detect(Path::new("/home/me/.vimrc")),
        Some(Source::Vim)
    );
    assert_eq!(
        Source::detect(Path::new("nvim/init.vim")),
        Some(Source::Vim)
    );
    assert_eq!(
        Source::detect(Path::new("nvim/init.lua")),
        Some(Source::Lua)
    );
    assert_eq!(
        Source::detect(Path::new(".emacs.d/init.el")),
        Some(Source::Emacs)
    );
    assert_eq!(Source::detect(Path::new("notes.txt")), None);
}

#[test]
fn vimrc_options() {
    let import = import(
        Source::Vim,
        r#"
" my vimrc
set nocompatible
set number relativenumber
set ts=8 sw=4 et   " indentation
set nowrap scrolloff=5
set clipboard+=unnamedplus
set colorcolumn=80,120
set foldmethod=marker
"#,
    );
    assert_eq!(import.settings["gutter"], json!({ "line_numbers": true }));
    assert_eq!(import.settings["relative_line_numbers"], json!("enabled"));
    assert_eq!(
        import.settings["tab_size"],
        json!(4),
        "shiftwidth wins over tabstop"
    );
    assert_eq!(import.settings["hard_tabs"], json!(false));
    assert_eq!(import.settings["soft_wrap"], json!("none"));
    assert_eq!(import.settings["vertical_scroll_margin"], json!(5));
    assert_eq!(
        import.settings["vim"],
        json!({ "use_system_clipboard": "always" })
    );
    assert_eq!(import.settings["wrap_guides"], json!([80, 120]));

    let skipped: Vec<(usize, &str)> = import
        .skipped
        .iter()
        .map(|s| (s.line, s.text.as_str()))
        .collect();
    assert_eq!(
        skipped,
        [(3, "set nocompatible"), (9, "set foldmethod=marker")]
    );
    assert!(import.skipped[1].reason.contains("foldmethod"));
}

#[test]
fn vimrc_mappings() {
    let import = import(
        Source::Vim,
        r#"
let mapleader = " "
nnoremap <leader>w :w<CR>
nnoremap <silent> <C-h> <C-w>h
inoremap jk <Esc>
vnoremap < <gv
nnoremap <leader>ff <cmd>Telescope find_files<cr>
nnoremap Q <Nop>
map Y y$
nnoremap <leader>x :call DoThing()<CR>
nnoremap <expr> j v:count ? 'j' : 'gj'
cnoremap w!! w !sudo tee %
nmap <leader>c <Plug>(comment)
"#,
    );
    assert_eq!(
        binding(&import, NORMAL, "space w"),
        Some(&json!("workspace::Save"))
    );
    assert_eq!(
        binding(&import, NORMAL, "ctrl-h"),
        Some(&json!(["workspace::SendKeystrokes", "ctrl-w h"]))
    );
    assert_eq!(
        binding(&import, INSERT, "j k"),
        Some(&json!("vim::NormalBefore"))
    );
    assert_eq!(
        binding(&import, "vim_mode == visual && !menu", "<"),
        Some(&json!(["workspace::SendKeystrokes", "< g v"]))
    );
    assert_eq!(
        binding(&import, NORMAL, "space f f"),
        Some(&json!("file_finder::Toggle"))
    );
    assert_eq!(binding(&import, NORMAL, "shift-q"), Some(&Value::Null));
    assert_eq!(
        binding(&import, "VimControl && !menu", "shift-y"),
        Some(&json!(["workspace::SendKeystrokes", "y $"]))
    );
    let lines: Vec<usize> = import.skipped.iter().map(|s| s.line).collect();
    assert_eq!(lines, [10, 11, 12, 13], "{:#?}", import.skipped);
}

#[test]
fn vimrc_blocks_are_reported_once_and_conditionals_are_entered() {
    let import = import(
        Source::Vim,
        r#"
function! Trim()
  set number
  %s/\s\+$//e
endfunction
augroup mine
  autocmd!
  autocmd BufWritePre * call Trim()
augroup END
if has('nvim')
  set cursorline
endif
lua << EOF
vim.opt.number = true
EOF
"#,
    );
    assert_eq!(
        import.settings.get("gutter"),
        None,
        "function bodies are not imported"
    );
    assert_eq!(import.settings["current_line_highlight"], json!("all"));
    let lines: Vec<usize> = import.skipped.iter().map(|s| s.line).collect();
    assert_eq!(lines, [2, 6, 10, 13], "{:#?}", import.skipped);
}

#[test]
fn init_lua() {
    let import = import(
        Source::Lua,
        r#"
-- options
local opt = vim.opt
vim.g.mapleader = " "
opt.number = true
opt.shiftwidth = 2 -- two spaces
vim.o.expandtab = true
vim.opt.clipboard:append("unnamedplus")
vim.opt.colorcolumn = { "80", "100" }
vim.opt.scrolloff = some_function()

local map = vim.keymap.set
map("n", "<leader>w", "<cmd>w<cr>", { desc = "Save -- file" })
map({ "n", "v" }, "<leader>y", '"+y')
vim.keymap.set(
  "i",
  "jk",
  "<Esc>"
)
vim.keymap.set("n", "<leader>e", function() require("nvim-tree.api").tree.toggle() end)
vim.api.nvim_set_keymap("n", "<C-s>", ":w<CR>", { noremap = true })
vim.cmd("set nowrap")
vim.cmd [[
  set cursorline
  nnoremap <leader>q :q<CR>
]]
require("lazy").setup({})
if true then
  print("hi")
end
"#,
    );
    assert_eq!(import.settings["gutter"], json!({ "line_numbers": true }));
    assert_eq!(import.settings["tab_size"], json!(2));
    assert_eq!(import.settings["hard_tabs"], json!(false));
    assert_eq!(
        import.settings["vim"],
        json!({ "use_system_clipboard": "always" })
    );
    assert_eq!(import.settings["wrap_guides"], json!([80, 100]));
    assert_eq!(import.settings["soft_wrap"], json!("none"));
    assert_eq!(import.settings["current_line_highlight"], json!("all"));

    assert_eq!(
        binding(&import, NORMAL, "space w"),
        Some(&json!("workspace::Save"))
    );
    let yank = json!(["workspace::SendKeystrokes", "\" + y"]);
    assert_eq!(binding(&import, NORMAL, "space y"), Some(&yank));
    assert_eq!(
        binding(&import, "vim_mode == visual && !menu", "space y"),
        Some(&yank)
    );
    assert_eq!(
        binding(&import, INSERT, "j k"),
        Some(&json!("vim::NormalBefore"))
    );
    assert_eq!(
        binding(&import, NORMAL, "ctrl-s"),
        Some(&json!("workspace::Save"))
    );
    assert_eq!(
        binding(&import, NORMAL, "space q"),
        Some(&json!("pane::CloseActiveItem"))
    );

    let skipped: Vec<(usize, &str)> = import
        .skipped
        .iter()
        .map(|s| (s.line, s.reason.as_str()))
        .collect();
    assert_eq!(
        skipped,
        [
            (10, "the value is computed, not written out"),
            (20, "the mapping calls a Lua function"),
            (27, "scripting and plugins are not imported"),
        ],
        "{:#?}",
        import.skipped
    );
}

#[test]
fn lua_is_never_executed() {
    // Nothing here is a literal assignment, so nothing may be imported.
    let import = import(
        Source::Lua,
        r#"
os.execute("rm -rf /")
for _, name in ipairs({ "number" }) do vim.opt[name] = true end
vim.opt.tabstop = tonumber(io.popen("echo 3"):read())
"#,
    );
    assert_eq!(Value::Object(import.settings), json!({ "vim_mode": true }));
    assert!(import.keymap.is_empty());
}

#[test]
fn a_stray_paren_in_a_lua_table_ends_the_table() {
    // It is not a value, so nothing is consumed: this used to loop until memory ran out.
    import(Source::Lua, "vim.keymap.set('n', 'x', { ) })\n");
}

#[test]
fn deep_nesting_is_cut_short_instead_of_overflowing_the_stack() {
    let deep = 100_000;
    let table = "{".repeat(deep);
    import(Source::Lua, &format!("vim.keymap.set('n', 'x', {table}"));
    import(Source::Emacs, &"(".repeat(deep));
    import(Source::Emacs, &")".repeat(deep));
    import(Source::Emacs, &"'".repeat(deep));
}

#[test]
fn emacs_init() {
    let import = import(
        Source::Emacs,
        r#"
;; keys
(global-set-key (kbd "C-x C-s") 'save-buffer)
(global-set-key (kbd "M-o") #'other-window)
(global-set-key "\C-cg" 'goto-line)
(keymap-global-set "C-c <f5>" #'my-custom-command)
(define-key global-map (kbd "C-;") 'comment-line)
(define-key org-mode-map (kbd "C-c a") 'org-agenda)
(global-set-key (kbd "C-z") nil)
(global-set-key (kbd "C-c l") (lambda () (interactive) (message "hi")))
(setq-default indent-tabs-mode nil
              tab-width 4)
(setq some-package-variable "ignored")
(global-display-line-numbers-mode 1)
(blink-cursor-mode -1)
(use-package magit
  :config
  (global-set-key (kbd "C-x g") 'magit-status))
"#,
    );
    assert_eq!(import.settings["base_keymap"], json!("Emacs"));
    assert_eq!(import.settings["hard_tabs"], json!(false));
    assert_eq!(import.settings["tab_size"], json!(4));
    assert_eq!(import.settings["gutter"], json!({ "line_numbers": true }));
    assert_eq!(import.settings["cursor_blink"], json!(false));

    assert_eq!(
        binding(&import, "Workspace", "ctrl-x ctrl-s"),
        Some(&json!("workspace::Save"))
    );
    assert_eq!(
        binding(&import, "Editor", "ctrl-x ctrl-s"),
        Some(&json!("workspace::Save"))
    );
    assert_eq!(
        binding(&import, "Editor", "alt-o"),
        Some(&json!("workspace::ActivateNextPane"))
    );
    assert_eq!(
        binding(&import, "Editor", "ctrl-c g"),
        Some(&json!("go_to_line::Toggle"))
    );
    assert_eq!(
        binding(&import, "Editor", "ctrl-;"),
        Some(&json!("editor::ToggleComments"))
    );
    assert_eq!(
        binding(&import, "Workspace", "ctrl-;"),
        None,
        "editor actions bind in Editor only"
    );
    assert_eq!(binding(&import, "Editor", "ctrl-z"), Some(&Value::Null));

    let lines: Vec<usize> = import.skipped.iter().map(|s| s.line).collect();
    assert_eq!(lines, [6, 8, 10, 18], "{:#?}", import.skipped);
    assert!(import.skipped[0].reason.contains("my-custom-command"));
}

#[test]
fn key_notation() {
    assert_eq!(
        keys::vim_keys("<C-S-p>", "\\").as_deref(),
        Some("ctrl-shift-p")
    );
    assert_eq!(
        keys::vim_keys("<leader>gG", ",").as_deref(),
        Some(", g shift-g")
    );
    assert_eq!(
        keys::vim_keys("<M-Left><F12><Space>", "\\").as_deref(),
        Some("alt-left f12 space")
    );
    assert_eq!(
        keys::vim_keys("a<b", "\\").as_deref(),
        Some("a < b"),
        "a lone < is a key"
    );
    assert_eq!(keys::vim_keys("<Plug>(x)", "\\"), None);
    assert_eq!(
        keys::emacs_keys("C-M-<return>").as_deref(),
        Some("ctrl-alt-enter")
    );
    assert_eq!(keys::emacs_keys("s-P").as_deref(), Some("cmd-shift-p"));
    assert_eq!(keys::emacs_keys("H-x"), None, "hyper cannot be typed");
}

#[test]
fn output_is_valid_json_and_report_lists_skipped_lines() {
    let import = import(
        Source::Vim,
        "set number\nnnoremap ; :\nset foldmethod=syntax\n",
    );
    let settings: Value = serde_json::from_str(&import.settings_json()).unwrap();
    assert_eq!(
        settings,
        json!({ "vim_mode": true, "gutter": { "line_numbers": true } })
    );
    let keymap: Value = serde_json::from_str(&import.keymap_json()).unwrap();
    assert_eq!(keymap, json!([]), "`:` alone leaves the command line open");
    let report = import.report();
    assert!(
        report.starts_with("Imported 2 settings and 0 key bindings."),
        "{report}"
    );
    assert!(report.contains("line 2: nnoremap ; :"), "{report}");
    assert!(report.contains("line 3: set foldmethod=syntax"), "{report}");
}

/// Every action the importers can emit must be a real action. The shipped keymaps are
/// validated by the app at startup, so "appears in a shipped keymap" is a cheap proxy
/// that needs no window.
#[test]
fn emitted_actions_exist_in_shipped_keymaps() {
    let keymaps = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/keymaps");
    let mut shipped = String::new();
    for dir in [
        keymaps.clone(),
        keymaps.join("macos"),
        keymaps.join("linux"),
    ] {
        for entry in std::fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            if path.extension().is_some_and(|e| e == "json") {
                shipped.push_str(&std::fs::read_to_string(path).unwrap());
            }
        }
    }
    let missing: Vec<&str> = keys::all_actions()
        .into_iter()
        .filter(|action| !shipped.contains(&format!("\"{action}\"")))
        .collect();
    assert!(
        missing.is_empty(),
        "actions not found in any shipped keymap: {missing:?}"
    );
}
