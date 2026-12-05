# Brief: NewVim start page with Devices (job 0081)

Read `PRODUCT.md` (repo root) first, especially **Message**. Then look at the brand art in this
folder: `logo-wordmark.png`, `logo-stacked.png`, `logo-monogram.png`, `app-icon-1024.png`.

## Why this exists

The owner rejected a first prototype because it "just looks like a clone of Zed". The stock
Zed launcher layout (title, a rule, a column of buttons, a list of recent projects) is the
anti-reference. Do not start from it.

NewVim is "familiar yet different from traditional editors: a blend of the past and the
present, for the future of developers." Its message: own your tools; Vim's soul in a new
body; coding as play; built for what's next.

The brand is loud pixel arcade art: amber "NEW" with a crimson drop, silver "Vim" on the
green Vim diamond, a cream console bezel around a CRT-black screen (the app icon).

## Native feel: Rex.app

The owner's reference for native Mac feel (`rex-reference.png`): chrome nearly disappears;
edge-to-edge near-black content; a slim title strip holding traffic lights, a sidebar toggle
and a title, with split controls at the far right; generous rounded window corners; no
visible panel borders. Present-day polish carrying the past's character.

## What the screen holds

The start page appears in every empty NewVim window. It must hold:

1. **Start actions:** Open File or Folder (⌘O), New File (⌘N).
2. **This Mac:** up to 5 recent folders, opened with ⌘1 to ⌘5:
   `newvim` (~/code), `notes` (~), `helpers` (~/src).
3. **Devices** (your other machines over your own Tailscale network):
   - Before you ask, NewVim has not contacted Tailscale (a firm product rule: nothing
     happens behind your back). It shows only folders you opened on other devices before,
     from local memory: `studio: ~/code/newvim` (2 hours ago), `studio: ~/dotfiles`
     (3 days ago), `atlas: /srv/site` (last week).
   - "Show Devices" (⌘⇧D) asks Tailscale. Then: `studio` macOS, online, Tailscale SSH;
     `pocket` iOS, offline; `atlas` Linux, offline at first, **comes online ~2 s later**.
   - **Signature moment:** when a device comes online it moves up into place in the list
     (online first) and stays highlighted until you look at it (hover or focus).
   - Choosing an online device shows its remembered folders and an editable
     `you@studio:~` line to open any folder. Opening one starts a connection
     ("Connecting over SSH…", "Starting NewVim on studio…") and opens a new window.
   - Other states, each needs a plain message and one action: built-in Tailscale not signed
     in ("Sign In…"), Tailscale switched off ("Start Tailscale"), Tailscale not installed
     ("Get Tailscale").

Device names are sample data; say so in small print.

## Deliverable

One self-contained HTML file at the path your task names (inline CSS and JS; Google Fonts
allowed; reference the PNGs in this folder by relative path). It must be interactive:
⌘⇧D / Show Devices works, the device that wakes up moves and highlights, clicking a device
expands it, opening a folder shows the connection step. Add a small state switcher outside
the window (Tailscale app / built-in signed out / stopped / not installed / first run).
Desktop at 1280×800 first; nothing breaks at 390 px wide.

Scale pixel art with `image-rendering: pixelated`. Keyboard works everywhere (Tab, arrows,
Enter, Escape); nothing is hover-only. Respect `prefers-reduced-motion`.

Verify by rendering it: a Playwright script is at
`/private/tmp/claude-501/-Users-grs-m5--t3-worktrees-newvim-macos-bb-0055-h1-6e475739fc736d39/c69ba10d-3a28-4d39-908f-4a4464648c8b/scratchpad/pw/`
(`playwright-core` installed; Chromium at
`~/Library/Caches/ms-playwright/chromium-1243/chrome-mac-arm64/Google Chrome for Testing.app/Contents/MacOS/Google Chrome for Testing`).
Save 3 screenshots (idle, after the device wakes, a device expanded) next to your HTML as
`<name>-1.png`, `<name>-2.png`, `<name>-3.png`, look at them, fix what is wrong once, then stop.
