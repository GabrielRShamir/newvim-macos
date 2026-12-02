# ADR 0002: Remove AI, telemetry, sign-in and collaboration

Status: accepted (2026-12-02). Phase 1 of the roadmap.

## Decision

Delete, not stub. These vendored crates leave the workspace:

| Area | Crates removed |
|------|----------------|
| Telemetry | `telemetry`, `telemetry_events` |
| AI | `language_model`, `language_model_core`, `agent_settings`, `cloud_llm_client`, `edit_prediction_types`, `zeta_prompt`, `context_server`, `oauth_callback_server` |
| Sign-in / cloud | `client`, `cloud_api_client`, `cloud_api_types`, `credentials_provider`, `zed_credentials_provider`, `http_client_tls`, `proxy_handshake` |
| Collaboration | `channel`, plus following / calls / shared projects inside `workspace`, `editor`, `project` |
| Flags | `feature_flags`, `feature_flags_macros` (flags become constants) |

This follows Gram's list and goes further: Gram kept `client` and `rpc`; we remove
`client` entirely and strip `rpc` of its transport.

## `rpc` and `proto`: what stays and why

`project` is written as "local store or remote store" throughout: about 1,500
references to `proto::` messages and the `AnyProtoClient` trait object. That split is
what makes remote editing (ADR 0005) work, so it stays. What goes is everything that
talks to a network:

- `rpc` keeps `proto_client.rs` (an in-process message dispatcher over a trait) and
  re-exports `proto`. `peer.rs`, `conn.rs`, `auth.rs`, `message_stream.rs`,
  `notification.rs` and the `async-tungstenite`, `rsa`, `zstd`, `sha2`, `base64`
  dependencies are deleted.
- `proto` is prost message structs: data only.

So the core has a message *protocol* but no *transport*. The only transport is the
`remote` crate (spawns `ssh`), used by the Tailscale module.

## Interface after the cut

- `Project::local(node_runtime, languages, fs, env, flags, cx)`: no `Client`, no `UserStore`.
- `Project::remote(remote_client, node_runtime, languages, fs, init_worktree_trust, cx)`.
- `Project::init(cx)`.
- `workspace::AppState { languages, fs, build_window_options, node_runtime, session }`.
- Gone from `Project`: `client()`, `user_store()`, `collaborators()`, `is_via_collab()`,
  `is_shared()`, `shared()`/`unshare()`, `remote_id()`, agent and context-server stores.
- Gone from `workspace`: `WorkspaceStore`, `FollowableItem`, `CollaboratorId`, calls,
  shared screens, auto-watch. `Panel::remote_id` no longer exists.
- Gone from `editor`: edit predictions, `CollaborationHub`, remote selections, following.
- Gone from settings: `agent`, `agent_servers`, `language_models`, `edit_predictions`,
  `context_servers`, `disable_ai`, `telemetry`, `calls`, `collaboration_panel`,
  `feature_flags`, `server_url`, `credentials_url`, agent fonts.
- `project::ProjectId` lives in `project` (it was in `client`).

## Result

Measured on macOS arm64 (see `docs/measurements.md`): 124.8 MB to 105.8 MB binary
(90.7 MB to 77.0 MB stripped), 766 to 691 packages in `cargo tree`, about 71,000 lines
deleted. `cargo tree -p newvim` no longer contains `reqwest`, `hyper`, `rustls`,
`aws-lc`, `tungstenite`, `rsa`, `tiny_http`, `tokio`, or any removed crate.

## Known leftovers (follow-up, none reachable at runtime)

- `workspace::MultiWorkspace` keeps its sidebar slot and several-projects-per-window
  logic behind `MultiWorkspaceEnabled` (a global, off by default). Zed drove it from
  agent settings. Either build a projects switcher on it or delete it.
- `editor`'s diff-review comment overlay (`git.rs`, about 1,200 lines): only an agent
  panel ever turned it on. Inert; delete.
- Ghost-text inlays (`InlayId::EditPrediction`, `EditPredictionStyles`) are kept as a
  general "text shown but not in the buffer" facility. Rename when something uses it.
- `assets/settings/default.json` still lists removed keys. They are ignored on load;
  pruned in phase 2 when the settings file is rewritten.
- `extension` still carries context-server manifest fields.
- `project`'s store-level `shared()`/downstream plumbing stays: the remote server binary
  uses it (ADR 0005).
- Integration tests under `crates/*/tests/` for `project` and `worktree` were not
  ported; `cargo test -p workspace --lib` and `cargo test -p editor --lib` were.

## Verification

- `cargo check -p newvim`: no errors, no warnings from workspace crates.
- `cargo test -p workspace --lib`: 309 passed. Six tests were removed with the features
  they covered (collab window title, collab project lookup, sidebar auto-open).
- The app launches and edits a file.

## Out of scope

- Removing `proto` from `project` (would also remove remote editing).
- Removing `http_client` (a trait; `gpui` uses it for image URLs). Only
  `BlockedHttpClient` is linked.
- Git hosting providers' API calls and language-server downloads: they go through the
  blocked client and fail closed. Deleting the dead code is follow-up work.
