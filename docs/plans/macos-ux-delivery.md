# NewVim macOS UX delivery

The release includes the owner-approved UX, not the old Workspace launcher with a new theme.
Authority: t3-box job 0081, its accepted native-build plan, PRODUCT.md, and the approved
`native.html`, `console.html`, and `settings2.html` under docs/design/mockups/start-page/.
The earlier Workspace-based surface brief is superseded by those approved mockups.

## Implementation and ownership

1. **Foundations (0085-0087): integrated.** Reuse newvim_arcade, the bundled pixel font,
   theme keys, system Reduce Motion, mode pill, and real ledger counters.
2. **Devices (0088): first dependency.** Build one model in newvim_tailnet, backed by
   remembered remote workspaces and real Tailscale results. No process or network call
   before an explicit Devices action; refresh only while visible. Use the same model
   in the home page, Settings and picker. Job 0055's helper support is integrated locally.
3. **Native home (0089): first visible delivery.** Replace the old launcher through
   newvim_home: approved wordmark/composition, Open/New actions, five numbered local
   save slots with full paths, remembered remote folders and live Devices states.
   Preserve Cmd-O, Cmd-N, Cmd-1..5, Cmd-Shift-D and the START status line.
4. **Console home (0090).** A second native renderer of the same home model, selected
   by start_page.style; cream bezel and keyboard cursor, with native as the default.
5. **Settings shell (0091): independent of Devices model work.** Add newvim_settings
   as a workspace tab. Cmd-comma opens it; All settings retains the existing window.
   Implement tested colon commands, schema-validated JSONC edits, the watched live file
   pane and changed-line feedback. Invalid files retain the last applied state.
6. **Settings panels (0092-0093).** Reuse the module registry, style/practice controls,
   key recorder, shared Devices model and ledger counters. Module eject semantics remain
   the explicit unresolved owner decision in job 0094; do not invent runtime unloading.
7. **Native verification, then delivery and cleanup.** Compare real app screenshots
   against approved references in dark and light, at compact and wide window sizes.
   Verify keyboard, focus, empty/loading/error/offline/sign-in states and Reduce Motion.
   Build/install one verified local app only after the new UX and regression checks pass.
   Preserve branch refs and dirty source before removing obsolete checkouts and binaries.

## Integration rules

- Shared-file hooks (root Cargo files, app main/modules, default settings and keymaps)
  have one integrator. Feature lanes own their module directories.
- Prototype HTML is a reference, never an embedded webview or a rasterized screen.
- Theme colours only; pixel type at approved sizes; existing UI and editor primitives.
- Real app size and real counters only. No illustrative module sizes, fabricated devices,
  fabricated connection success or simulated privacy counts in the shipping app.
- Built-in sign-in exposes the real link or terminal command until job 0082 is resolved.
- Each slice needs focused tests, a compiling native hook and a screenshot comparison.
- PR 30 currently supplies foundations/stability, not the finished UX or a stable release.
- Automatic scheduling and destructive cleanup remain disabled until final verification.
