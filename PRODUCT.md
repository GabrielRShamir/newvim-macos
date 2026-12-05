# Product

<!-- impeccable:product-schema 1 -->

## Platform

macos

Native macOS desktop app (Rust, GPUI). Not one of Impeccable's web/ios/android values: follow
native macOS manners, never web-app ones.

## Users

Developers who live in the keyboard. NewVim's owner describes the feel as "familiar yet
different from traditional editors: a blend of the past and the present, for the future of
developers." They come with Vim, Helix or Emacs habits and expect a native Mac app.

## Product Purpose

NewVim is a macOS editor and workspace built from Zed's editor crates, with AI, telemetry,
sign-in and collaboration removed (not switched off). It is made of switchable modules
(ADR 0001): Vim/Helix editing, Org mode, tabs controller, config import, data-only
extensions, and Tailscale remote editing.

## Message

Confirmed by the owner (2026-12-04), all four:

1. **Own your tools.** No AI, no account, no cloud, no telemetry. Your editor, your machines, your tailnet.
2. **Vim's soul, new body.** Modal editing's long craft, reborn as a native modern app, not a terminal relic.
3. **Coding as play.** The arcade era's joy: computers felt fun, personal and a little magical.
4. **Built for what's next** (lighter): many machines, remote by default, keyboard-fast, modular.

NewVim must never read as a Zed clone. Zed is the engine; the identity is NewVim's own.

## Positioning

A fast native editor with modal editing at its heart and nothing phoning home: no account,
no AI, no downloads. Remote work happens over the user's own tailnet, not a vendor's servers.

## Operating Context

- Daily editing on a Mac, with other Macs, Linux boxes and phones on the same tailnet.
- Remote editing: pick a device, open a folder on it over SSH, work in a new window
  (ADR 0005). The device side runs `newvim-remote-server`, copied over by the app.
- Tailscale comes from the installed Tailscale app, or from the built-in `newvim-tsnet` helper
  in a "with Tailscale" build (D029).

## Capabilities and Constraints

- Nothing runs until asked (ADR 0007): no helper process at start-up; Tailscale is asked only
  when its interface opens.
- No AI anywhere in the app (ADR 0002). OpenUI is used only for hand-written prototypes,
  never shipped.
- Themes are data: every colour is a theme key; no hard-coded colours (docs/design/README.md).
- Host keys for Tailscale SSH peers are pinned from Tailscale's own status; a changed key is
  refused.
- Undecided: how the built-in helper signs in from the UI (today only `newvim-tsnet up` in a
  terminal); check-mode Tailscale SSH (job 0054).

## Brand Commitments

- Name: NewVim. The logo is loud retro arcade lettering, amber over crimson, on the Vim green
  diamond (`docs/design/brand/`).
- "The brand lives at the edges, and the code gets the quiet middle." Brand colour is a
  signal, never a fill (docs/design/README.md).
- Default dark theme: NewVim Arcade (D036). A true light theme exists (D037).

## Evidence on Hand

- Design system and tokens: `docs/design/README.md`, `scripts/gen_newvim_theme.py`,
  `docs/design/mock.html`.
- Screenshots of the app: `bb files .` (`files/0071-*.png`).
- No users, testimonials or metrics exist; do not invent any.

## Product Principles

1. Keyboard first, mouse welcome.
2. Calm by default, loud on purpose.
3. Nothing happens behind the user's back: no network, process or download they did not ask for.
4. Say what is true: every state (missing, stopped, needs sign-in, offline) is named plainly
   with what to do next.
5. Native macOS manners over web conventions.

## Accessibility & Inclusion

Contrast is tested, not hoped for: body text 4.5:1, dim UI text 3:1 (the theme generator
fails otherwise). Nothing is hover-only.
