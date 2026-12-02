# ADR 0008 · Tabs controller

## Decision

Route tab and pane commands through `TabsController<B>`. A `Backend` owns
handles, storage and focus. The app will adapt the existing workspace panes.
`MemoryBackend` uses `newvim_panes` and works without a window or a direct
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

## Scope

The Zed backend, tab metadata, persistence, GUI appearance, and window
lifecycle are outside this decision.

## Open questions

Can Zed approve dirty-buffer closure synchronously, or should the adapter
request approval and submit the command once it resolves? Should an empty
layout dismiss the window? Which workspace commands should supply tab IDs?
