# Workspace basics

The default build includes the `workspace-tools` module. It supplies the project title,
file outline, project symbol search, tab switcher, diagnostics and read-only Git reports
(Bots Box decision D009, issue #6).

On macOS:

| Tool | Menu | Default shortcut |
| --- | --- | --- |
| File outline | Go > File Outline | Cmd+Shift+O |
| Project symbols | Go > Go to Project Symbol | Cmd+T |
| Tab switcher | Go > Switch Tab | Ctrl+Tab / Ctrl+Shift+Tab |
| Diagnostics | View > Project Diagnostics | Cmd+Shift+M |
| Git status | Git > Git Status | Ctrl+Shift+G |
| Git diff | Git > Git Diff | Command palette or menu |

The title follows the active file and project; `window_title_format` can also include
`${branch}`. `title_bar.show` controls its visibility. File outlines use the language's
available syntax or symbol support; project symbols and diagnostics require an available
language server. Language servers remain
off by default, and NewVim does not download them.

Git reports are snapshots of the active local repository. Reopen a report to refresh it.
Status includes untracked files; diff shows tracked staged and unstaged patches. Reports
cannot stage, discard or commit changes. Ctrl+Shift+G opens Status in place of the
inherited binding to an unavailable Git panel. User keymaps still load after module keys.

`cargo build -p newvim --no-default-features` excludes the module. To include just these
tools alongside core editing, add `--features workspace-tools`. Add `syntax` for built-in
grammar support.
