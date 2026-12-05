# Agent guide for NewVim

## Priority (owner, 2026-12-04)

- macOS stability first: the goal is a stable NewVim that works every day on macOS.
- No Windows or Linux hands-on work (platform features, polish, testing) unless a job says so. They come later, with a native feel as their focus.
- Keep CI compiling on all three: don't break the Linux or Windows builds.

## CI

- `.github/workflows/ci.yml`: pull requests run macOS only; pushes to `main` run macOS, Linux and Windows, and Linux/Windows are non-blocking. So a PR can pass while breaking Linux/Windows: check `main`'s run after merging.

## Decisions

- The job board (`bb`, stored on this machine's local `botsbox` branch, not on GitHub) holds jobs and the owner's decisions. Run `bb decisions .` before starting; they are binding.
