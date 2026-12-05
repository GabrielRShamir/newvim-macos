# Brief: NewVim Settings, round 2 (job 0081)

Read `PRODUCT.md` (Message) and `BRIEF.md` first. Then open `native.html` in this folder and
study it closely: the owner chose it as the start page. Settings must speak the same
language (type, colour, Silkscreen numerals, Vim-style status line with a mode pill, the
diamond mark, scanline moments, borderless Rex-style window).

## What the owner rejected

`settings.html` (round 1) "seems like a bad clone of Rex with PNGs slapped on it, and we
are missing a lot of core ideas and features." Do not reuse its layout: no System
Settings sidebar of coloured icon tiles and no grouped rounded-row cards as the structure.
Its Devices content (Tailscale source, devices, server program, security) is still correct
and must reappear, rebuilt in the new design.

## The owner's core ideas: all four must be visible and usable

1. **Modules you slot in** (ADR 0001, 0007). NewVim is a small core plus modules. Each
   module has a name, a one-line summary, a size cost in the app, and its own keymap.
   Real modules (sizes are illustrative): Vim & Helix (1.9 MB), Org (1.2 MB), Tabs
   (0.4 MB), Tailscale / Devices (0.6 MB; the helper adds 20.9 MB in "with Tailscale"
   builds), Extensions (0.8 MB), Key Playground (0.2 MB), Config Import (0.5 MB); Code
   extensions via WASM (6.7 MB) are **off** because they exceed the 2 MB rule. Show the
   whole app's size budget filling up as modules are inserted.
2. **Config is files** (ADR 0003). `~/.config/newvim/settings.json` (JSON with comments)
   and `keymap.json` are the truth, watched live. Every control shows the line it writes.
   A mistake in the file is not applied: the previous state stays and the error is shown.
   **Import** from Vim, Neovim or Emacs: Lua is never run; untranslated lines are listed
   one by one.
3. **Editing style and keys** (ADR 0003). Standard, Vim, Helix or Emacs, with a live
   practice buffer to try the style right there; it only sets `base_keymap`, `vim_mode`,
   `helix_mode`. Key bindings are changed by recording keys; which-key shows what comes
   next after a prefix.
4. **Nothing phones home** (ADR 0002, 0007). A visible ledger of everything that could
   touch the network or start a process, each with its state: HTTP client (refuses every
   request, always), Telemetry/AI/sign-in (removed, not switched off), Tailscale CLI (runs
   only when you open Devices), Language servers (off; start only if already installed,
   per language), Remote server (runs on the other machine only when you open a folder
   there), Downloads (none, ever).

## The owner's four concepts: combine all of them

- **Command-first.** A `:set`-style command line at the top. Typing finds and changes
  anything (`:set tab_size=2`, `:module org off`, `:style helix`, `:devices`). Browsing is
  the second way, not the first.
- **Module rack.** The structure is built around modules as cartridges you insert or
  eject, each opening its own panel, keys and cost.
- **Live file beside the UI.** The real `settings.json` sits beside the controls and
  changes line by line, with a highlight on the line that just changed.
- **Arcade soul, as on the start page.** Big pixel numerals, mode pills, the status line,
  a scanline moment when something is inserted or a device joins.

## Devices (from round 1, rebuilt)

Tailscale source (installed app first, built-in helper second, sign in/out for the
built-in one, stopped/missing states); your devices online first with Tailscale SSH /
regular SSH / offline, remembered folders, open a folder, add by address, the device that
comes online about 2 s after opening; the server program copied over SSH (macOS arm64 and
Linux x86_64 present, Linux arm64 missing with how to build it; client and server must
match); host keys pinned from Tailscale, a changed key refused. Nothing asks Tailscale
until Devices is opened.

## Deliverable

`settings2.html` in this folder: self-contained, interactive, keyboard-first (the command
line works for real against the mock state; Tab, arrows, Enter, Escape), 1280×800 first,
nothing breaks at 390 px, `prefers-reduced-motion` respected. Sample data; say so.
Verify with Playwright as `BRIEF.md` describes: save `settings2-1.png` (module rack with the
live file), `settings2-2.png` (a `:set` command just applied, file line highlighted),
`settings2-3.png` (Devices after the device joins), `settings2-4.png` (the Nothing phones
home ledger). Look at them, fix once, stop.
