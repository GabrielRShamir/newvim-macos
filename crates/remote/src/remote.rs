pub mod command;
pub mod json_log;
pub mod protocol;
pub mod proxy;
pub mod remote_client;
pub mod remote_identity;
mod transport;

#[cfg(target_os = "windows")]
pub use remote_client::OpenWslPath;
pub use remote_client::{
    CommandTemplate, ConnectionIdentifier, ConnectionState, Interactive, RemoteArch, RemoteClient,
    RemoteClientDelegate, RemoteClientEvent, RemoteConnection, RemoteConnectionOptions, RemoteOs,
    RemotePlatform, connect, has_active_connection,
};
pub use remote_identity::RemoteConnectionIdentity;
pub use transport::docker::DockerConnectionOptions;
pub use transport::ssh::{SshConnectionOptions, SshPortForwardOption};
pub use transport::tailscale_check::tailscale_approval_url;
pub use transport::wsl::WslConnectionOptions;
#[cfg(target_os = "windows")]
pub use transport::wsl::wsl_path_to_windows_path;

#[cfg(any(test, feature = "test-support"))]
pub use transport::mock::{
    MOCK_STDIO_FRAME_HEX, MockConnection, MockConnectionOptions, MockConnectionRegistry,
    MockDelegate,
};

/// Basename of the installed server, before the channel and version suffix.
pub const SERVER_BINARY_NAME: &str = "newvim-remote-server";

/// The version printed by the remote binary and used to locate it on the host.
pub fn server_version(
    channel: release_channel::ReleaseChannel,
    version: &semver::Version,
) -> String {
    match channel {
        release_channel::ReleaseChannel::Dev | release_channel::ReleaseChannel::Nightly => {
            if let Some(commit) = option_env!("NEWVIM_REMOTE_COMMIT") {
                return commit.to_owned();
            }
        }
        _ => {}
    }
    version.to_string()
}
