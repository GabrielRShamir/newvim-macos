# ADR 0008: Tabs controller

Status: accepted (2026-12-02). Phase 7 of the roadmap. The controller, the memory backend
and the workspace adapter `newvim_tabs_ui` are done.

## Decision

Route tab and pane commands through `TabsController<B>`. A `Backend` owns
handles, storage and focus. The app adapts the existing workspace panes
(`WorkspaceBackend`, below). `MemoryBackend` uses `newvim_panes` and works without a window or a direct
GPUI dependency. Policy names and presets follow
[Bonsplit](https://bonsplit.alasdairmonk.com/).

## Public interface

`TabsController` creates, closes, selects and moves tabs, splits and closes
panes, handles directional focus, and reads tab order and selection.
`Config` controls permitted operations and placement. Configuration and handle
validation precede veto hooks. Automatic source-pane closure is part of its
parent command, so a veto leaves the tab in place. Notifications report the
completed command, then any pane closure and new focus. The controller can
close the final pane when explicitly configured, leaving an empty layout.
`backend_mut` reaches the backend for host operations the controller does not cover.

## Workspace adapter (`crates/newvim_tabs_ui`)

- `WorkspaceBackend<'a>` implements `Backend` over a `Workspace`. It borrows `&mut Window`
  and `&mut App` for one command. Pane IDs are pane `EntityId`s and tab IDs are item
  `EntityId`s. `offer(item)` gives `create_tab` an item, because an ID cannot carry one.
- `with_controller(&workspace, window, cx, |tabs| ...)` runs commands under the current
  preset and delegate.
- `set_delegate(&workspace, delegate, cx)` installs a delegate. A delegate implements
  `Delegate<WorkspaceBackend<'a>>` for all `'a`. The alias for this is `WorkspaceDelegate`.
- `config(cx)` maps the `tabs.preset` setting (`"default"`, `"single_pane"` or
  `"read_only"`) to a `Config`. The adapter reads it at every check, so a settings reload
  applies immediately.
- `MODULE` (Cargo feature `tabs`) installs the adapter on every new workspace.

The hooks govern the real UI. A controller command only uses the same paths:

- `should_close_tab` and `allow_close_tabs`: `Pane::set_can_close_item` runs for every item
  that a close command would close (close button, `cmd-w`, close all/others/clean/to the side).
- `should_split_pane` and `allow_splits`: `Workspace::set_can_split` runs before every
  center split (split actions, split-and-move/clone, open in split, drag to split, and
  move-to-pane when no pane exists). A vetoed `split_pane` returns the source pane. The
  pane's `set_can_split` also hides drag-to-split targets.
- `allow_tab_reordering` and `allow_cross_pane_tab_move`: the pane's `set_can_drop` (tab drag
  and drop).
- `did_*` come from `pane::Event` (`AddItem`, `RemovedItem`, `ActivateItem`, `Focus`,
  `Remove`) and `workspace::Event::PaneAdded`. They fire once the edit's effects flush. A
  removal whose item turns up in another pane is reported as `did_move_tab`. A UI edit uses
  Zed's event order, so a new tab reports `did_select_tab` before `did_create_tab`. A
  controller's `did_*` also come from these events. The controller's own notifications are
  dropped, so nothing is reported twice. A controller's vetoes are asked once, by the
  controller, and the pane hooks do not ask again.

The vendored edits are marked `// NewVim: tabs controller veto hook`. They add
`Pane::set_can_close_item` and `set_can_drop` in `pane.rs`, and `Workspace::set_can_split`
and `center()` in `workspace.rs`.

## Answers to the open questions

- Dirty-buffer closure: the veto runs first and synchronously, before any save prompt. Zed's
  save prompt then runs as it does today and may still cancel the close. `did_close_tab`
  fires only when the tab is actually removed. Through the controller, `close_tab` removes
  a clean tab within the command. A dirty tab closes after the prompt, so `true` means
  "approved", not "gone".
- Empty layout: Zed never removes the last center pane, so no window is dismissed.
- Tab IDs: item `EntityId`s. Any workspace command that adds, removes or activates an item
  supplies them.

## Out of scope

- A UI veto for `should_create_tab`. Refusing an item at insertion would drop items that are
  being moved, including dirty ones. Creation is reported only, and the read-only preset does
  not block opening files. This matches `Config::read_only` ("the host can still populate
  tabs").
- `should_close_pane` and `auto_close_empty_panes` in the UI. Zed closes an emptied pane itself.
- `did_move_tab` for a reorder within one pane (drag, swap item). Zed emits no event for a
  reorder. Moves across panes are reported. Closing by the `max_tabs` limit also skips the veto.
- Tab metadata (titles, icons, badges), persistence, tab bar appearance and window lifecycle:
  the workspace keeps owning them.
- Collapsing a layout restored from an earlier session. A window that was split before
  `single_pane` was chosen reopens split; the preset only refuses new splits.

## Open decisions (for the user)

1. **Should `read_only` also stop new tabs?** Today it stops closing, reordering and
   moving by drag; files can still be opened, which matches `Config::read_only` ("the host
   can still populate tabs"). Options: (a) keep it; (b) also hide the "+" button and block
   New File under `read_only`. Recommendation: (a) until there is a concrete kiosk-style
   use; (b) is a small, safe addition when there is.
2. **Keyboard moves under `read_only`.** Drag-and-drop is blocked, but the "move item to
   pane" and "swap item" actions still move tabs. Blocking them needs one more hook in
   `workspace.rs`. Recommendation: add it together with 1(b).
3. **`tabs.preset` in the settings window.** It is in the settings file and the default
   settings, not yet a row in the window. Recommendation: add it with the next settings
   window pass.
