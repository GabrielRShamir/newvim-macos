---
version: 1
slug: "crates-newvim-src-home-rs"
primary_target: "crates/newvim/src/home.rs"
related_targets: []
---

# Start page: remote work and devices

Scope: the empty-window launcher (`crates/newvim/src/home.rs`) gains a Devices column. Mode: Operate.
Audience and job: a keyboard-first developer opening work, here or on another of their machines over their tailnet.
Constraints: nothing asks Tailscale until the user opens the Devices list (ADR 0007); remembered remote folders come from the local database only. Installed Tailscale first, built-in helper second (job 0055). Theme keys only. Native GPUI controls.
Unresolved: in-app sign-in for the built-in helper (today `newvim-tsnet up`).

## Direction contract

THESIS: Your machines are one workbench. Local and remote work sit side by side on the start page. This refuses the default of a hidden "Remote" dialog behind a menu item.

OWN-WORLD: NewVim Arcade: warm-dark surface, IBM Plex Sans UI, Lilex for paths and host names, amber for "you are here" and for changes, green for reachable, muted for offline. Status dots, not badges. Hairline `border_variant` rules.

STORY: The user sees the folders they used on other devices, presses one key to show their devices, watches them settle into order, and opens a folder in a new window.

FIRST VIEWPORT: "Workspace" title. Below a rule, three columns: actions (12rem), This Mac recents, Devices (status line, remembered remote folders, "Show devices ⌘⇧D"). Primary action: Open File or Folder.

FORM: Start page, ranked 3 of 7, dealt lead; signature move: a device that comes online moves up its list in place and stays amber until focused (fused from the gate-board challenger). Seed key 73879c8f.

FINISH: unreviewed and undocumented is unfinished; this build ends with the finish review, the verdict, DESIGN.md, and every shipping raster carrying its provenance
