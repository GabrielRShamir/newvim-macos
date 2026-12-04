# ADR 0006: Org mode

Status: accepted (2026-12-02). Phase 5 of the roadmap.

## Decision

Keep outline and Org editing in `newvim_org`. Its only dependency is the
workspace's Unicode display-width library. The Org module (`newvim_org_ui`, below)
registers the editor actions and key bindings under ADR 0001. Markdown uses the same
outline, folding, checkbox and heading-editing functions through `Flavor`.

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

## The module (`newvim_org_ui`, feature `org`)

`newvim_org` stays windowless. `newvim_org_ui` reads the buffer, asks `newvim_org` what to
change and applies the answer to the editor. It applies to files by extension: `.org`
(Org) and `.md`/`.markdown` (Markdown).

| Key | Action | Where |
|-----|--------|-------|
| Tab | `org::Cycle`: fold the heading, show its subheadings, show all. In a table: align and go to the next cell | Org, Markdown (headings) |
| Shift-Tab | `org::CycleGlobal`: top level, all headings, everything. In a table: previous cell | Org anywhere; Markdown on a heading only |
| Cmd/Ctrl-Enter | `org::Toggle`: tick the checkbox, or move the heading to its next TODO state | Org, Markdown (checkboxes) |
| Alt-Left / Alt-Right | `org::Promote` / `org::Demote` | Org |
| Alt-Shift-Left / -Right | `org::PromoteSubtree` / `org::DemoteSubtree` | Org |
| Alt-Enter | `org::OpenLink`: URL, file, or heading in this file | Org |
| menu Go > Agenda | `org::Agenda` | everywhere |

- **A command that has nothing to do passes the key on.** Tab on an ordinary line still
  indents, Alt-Left still moves by a word, Cmd-Enter still opens a line below. This answers
  "where do Org keys take precedence": only where they mean something.
- **Folds are ordinary editor folds.** The current folds are read back as hidden line
  ranges, `newvim_org` computes the next state, and the editor's folds are replaced. Folds
  made by other means take part in the cycle like any other.
- **Highlighting** is a built-in tree-sitter grammar (`crates/tree_sitter_org`, the C
  sources of `tree-sitter-org` 1.3.3, MIT) with our own queries in
  `crates/grammars/src/org`. TODO keywords are colored by a query predicate
  (`TODO`, `NEXT`, `WAITING` open; `DONE`, `CANCELLED` closed). Source blocks inject their
  language.
- **Agenda** is a tab, not a dock panel, opened in a split to the right of the editor
  (decision D043; research in `docs/research/org-agenda-placement.md`). It reads every
  `.org` file in the open folders from disk when opened, and again whenever one changes
  on disk, and lists deadlines, scheduled items and undated
  open TODOs, soonest first, grouped by day ("Today", "Tomorrow", a date, "overdue",
  "No date"). A click opens the heading in the editor beside it. "Today" is the machine's local date.

Known limits, each marked `// shortcut:` in the code: detection is by file extension, so
an untitled buffer is not Org; the agenda does not see unsaved edits; `id:` and `#custom-id` links are not followed; custom TODO keywords
(`#+TODO:`) work in commands but are not highlighted, and the other way round `NEXT`,
`WAITING` and `CANCELLED` are colored but only `TODO` and `DONE` are keywords for the
commands and the agenda until a `#+TODO:` line declares them; timestamps in prose are not
highlighted (the grammar only tags them on planning lines).

## Scope

Repeat expansion, Babel (never), export, clocking, table formulas and drawers other
than skipping properties are out of scope.

## Open questions

None. The agenda opens in a side split (D043). Vim bindings follow evil-org (D030).
