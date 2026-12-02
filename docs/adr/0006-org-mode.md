# ADR 0006 · Org mode core

## Decision

Keep outline and Org editing in `newvim_org`. Its only dependency is the
workspace's Unicode display-width library. The eventual Org module will register
editor actions and key bindings under ADR 0001. Markdown uses the same outline,
folding, checkbox and heading-editing functions through `Flavor`.

## Public interface

- `outline`, `fold_range`, `cycle_visibility` and
  `cycle_global_visibility` take or return zero-based, half-open line ranges.
- `cycle_todo`, `toggle_checkbox`, `promote_heading`, `demote_heading`
  and `edit_table` compute replacements in the original UTF-8 buffer. Apply
  multiple edits in one transaction, from the highest byte offset down.
  `edit_table` also returns a cursor offset in the resulting buffer.
- `link_at` returns a borrowed link and destination. `agenda` returns borrowed
  occurrences from supplied file contents, optionally filtered by an inclusive
  Gregorian date range. A heading with both planning dates emits two occurrences.

## Scope

Editor integration, link resolution, repeat expansion, Babel, export, clocking,
table formulas, drawers other than skipping properties, and grammars are outside
this decision.

## Open questions

Where should Org key bindings take precedence over Vim and editor commands?
How will line folds be translated and reconciled with existing editor folds?
Which files and local date should the agenda use?
