//! The remote-project message protocol, without a transport.
//!
//! NewVim keeps Zed's `proto` messages and the in-process [`AnyProtoClient`] dispatcher
//! because `project` is written as "local store or remote store" throughout. Zed's
//! collaboration transport (websocket connection, peer, RSA auth, notifications) is
//! deleted: the only transport is the optional `remote` crate (see docs/adr/0002).

pub use proto;
pub use proto::{Receipt, TypedEnvelope, error::*};

mod proto_client;
pub use proto_client::*;
