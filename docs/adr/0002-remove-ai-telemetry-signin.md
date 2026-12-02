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
- `workspace::AppState { languages, fs, build_window_options, node_runtime, session }`.
- `Project::init(cx)`.
- No `is_via_collab`, collaborators, following, or `WorkspaceStore`.

## Verification

- `cargo check -p newvim`, `cargo test -p workspace --lib`, `cargo test -p newvim_panes`.
- `cargo tree -p newvim` contains none of the removed crates, and none of
  `async-tungstenite`, `tiny_http`, `rsa`.
- Release binary size and idle RSS before and after, recorded in `docs/measurements.md`.

## Out of scope

- Removing `proto` from `project` (would also remove remote editing).
- Removing `http_client` (a trait; `gpui` uses it for image URLs). Only
  `BlockedHttpClient` is linked.
- Git hosting providers' API calls and language-server downloads: they go through the
  blocked client and fail closed. Deleting the dead code is follow-up work.
