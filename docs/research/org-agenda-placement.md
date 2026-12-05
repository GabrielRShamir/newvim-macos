# Where the Org agenda lives: tab, side split or dock panel

Research for job 0056 (ADR 0006 open question). The owner asked for more research
before choosing. Code read on `bb/0056` at `b7322ae`, 2026-12-04.

## 1. What the agenda is today

- `org::Agenda` (`crates/newvim_org_ui/src/agenda.rs`) opens an `AgendaPage` as a
  **tab** in the active pane. A second call reuses the tab and rescans.
- It reads every `.org` file in the open folders **from disk**, once, when opened or
  when Refresh is clicked. Saving a file does not update it; unsaved edits are never seen.
- Rows: time and kind (8 rem), TODO keyword, title, file name. Grouped by day.
  The layout assumes the width of an editor tab.
- A click opens the heading with `open_abs_path` in the workspace's active pane.

## 2. How other tools place their agenda

From each tool's documented settings (not re-checked against current releases):

| Tool | Where the agenda goes | User can change it |
|------|----------------------|--------------------|
| Emacs Org | Its own buffer in a window. `org-agenda-window-setup`: `reorganize-frame` (default, splits the frame), `other-window`, `current-window`, `only-window`, `other-tab`, `other-frame`. `F` (follow mode) shows the item under the cursor in the other window. | Yes |
| nvim-orgmode | A window: `win_split_mode` = `horizontal` (default), `vertical`, `auto`, `float`, `tabnew`. | Yes |
| Logseq | A "Scheduled and deadline" section on today's journal page. No sidebar by default; any page can be pinned to the right sidebar. | Partly |
| Obsidian (Tasks, Day Planner plugins) | Task queries live inside notes; Day Planner adds a sidebar timeline. | Per plugin |
| VS Code (Todo Tree, Org extensions) | Todo Tree is a side-bar tree. Org agenda extensions open an editor tab. | Side bar can move |

Pattern: Org-native tools treat the agenda as a **view placed next to the editor in a
split**, chosen by the user, not as a fixed sidebar. Sidebars appear for flat TODO lists
(Todo Tree, Day Planner), which are narrow by design.

## 3. What each option costs in NewVim

| | Tab (today) | Tab opened in a side split | Dock panel |
|-|-------------|----------------------------|------------|
| Stays visible while editing | Only if the user splits by hand | Yes | Yes |
| New code | none | ~5 lines: `Workspace::split_item(SplitDirection::Right, ..)` instead of `add_item_to_active_pane` | ~70 lines `impl Panel` (model: `crates/newvim/src/project_tree.rs:650`), a toggle action, a dock button |
| New settings | none | none | dock side, width, button, starts open: new keys in the vendored `settings_content` plus schema, or no settings and a fixed right dock |
| Layout | fits | fits (half width) | 240 px default: title column must truncate; time and file columns need a narrow layout |
| Where clicks open | active pane | the editor pane beside it | the editor centre (already how panels work) |
| Survives restart | no (not serialised) | no | panel open/closed state is saved by the dock |
| Fits ADR 0001 | yes | yes | yes, the panel stays inside `newvim_org_ui` |
| Fits ADR 0007 (size) | yes | yes | yes, no new dependency |

## 4. The bigger gap is freshness, not placement

An agenda that stays on screen is only useful if it is current. Today it goes stale on
the first save. Either "always visible" option needs the agenda to rescan when an
`.org` file changes on disk: subscribe to the project's worktree updates
(`project::Event::WorktreeUpdatedEntries`, `crates/project/src/project.rs:311`) and rescan when a changed path ends in
`.org`. That is the same work for a split and for a panel. Seeing unsaved edits
(reading open buffers instead of disk) is a separate, larger step.

## 5. Findings

- Placement and liveness are separate decisions. Liveness is needed by both
  "stays open" options and should come first.
- A side split gives "stays open beside the editor" with the least code and keeps the
  wide layout. It matches Emacs's default and nvim-orgmode's split modes.
- A dock panel gives a toggle button, a remembered open state and a fixed place, at the
  price of a narrow layout and new settings in a vendored crate.
- Neither choice conflicts with an accepted decision (D001, D006, D007, D030).

## 6. Outcome

The owner chose a side split with live refresh (question 0075, decision D043).
Built in job 0056.
