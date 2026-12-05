//! Provides constructs for the NewVim app version and release channel.

#![deny(missing_docs)]

use std::{env, str::FromStr, sync::LazyLock};

use gpui::{App, Global};
use semver::Version;

/// stable | dev | pre-alpha | nightly | preview
pub static RELEASE_CHANNEL_NAME: LazyLock<String> = LazyLock::new(|| {
    if cfg!(debug_assertions) {
        env::var("ZED_RELEASE_CHANNEL").unwrap_or_else(|_| compile_time_release_channel_name())
    } else {
        compile_time_release_channel_name()
    }
});

/// When a crate in zed is used as a dependency that uses the `crane` nix
/// library, it vendors each crate separately and builds it in isolation, which
/// makes the `include_str!` fail.
///
/// The build script checks for `$ZED_RELEASE_CHANNEL` and emits the `cfg`
#[cfg(__do_not_set_zed_release_channel)]
fn compile_time_release_channel_name() -> String {
    env!("ZED_RELEASE_CHANNEL").trim().to_string()
}

#[cfg(not(__do_not_set_zed_release_channel))]
fn compile_time_release_channel_name() -> String {
    include_str!("../../newvim/RELEASE_CHANNEL")
        .trim()
        .to_string()
}

#[doc(hidden)]
pub static RELEASE_CHANNEL: LazyLock<ReleaseChannel> =
    LazyLock::new(|| match ReleaseChannel::from_str(&RELEASE_CHANNEL_NAME) {
        Ok(channel) => channel,
        _ => panic!("invalid release channel {}", *RELEASE_CHANNEL_NAME),
    });

/// The app identifier for the current release channel, Windows only.
#[cfg(target_os = "windows")]
pub fn app_identifier() -> &'static str {
    match *RELEASE_CHANNEL {
        ReleaseChannel::Dev => "NewVim-Editor-Dev",
        ReleaseChannel::PreAlpha => "NewVim-Editor-PreAlpha",
        ReleaseChannel::Nightly => "NewVim-Editor-Nightly",
        ReleaseChannel::Preview => "NewVim-Editor-Preview",
        ReleaseChannel::Stable => "NewVim-Editor-Stable",
    }
}

/// The Git commit SHA that NewVim was built at.
#[derive(Clone, Eq, Debug, PartialEq)]
pub struct AppCommitSha(String);

struct GlobalAppCommitSha(AppCommitSha);

impl Global for GlobalAppCommitSha {}

impl AppCommitSha {
    /// Creates a new [`AppCommitSha`].
    pub fn new(sha: String) -> Self {
        AppCommitSha(sha)
    }

    /// Returns the global [`AppCommitSha`], if one is set.
    pub fn try_global(cx: &App) -> Option<AppCommitSha> {
        cx.try_global::<GlobalAppCommitSha>()
            .map(|sha| sha.0.clone())
    }

    /// Sets the global [`AppCommitSha`].
    pub fn set_global(sha: AppCommitSha, cx: &mut App) {
        cx.set_global(GlobalAppCommitSha(sha))
    }

    /// Returns the full commit SHA.
    pub fn full(&self) -> String {
        self.0.to_string()
    }

    /// Returns the short (7 character) commit SHA.
    pub fn short(&self) -> String {
        self.0.chars().take(7).collect()
    }
}

struct GlobalAppVersion(Version);

impl Global for GlobalAppVersion {}

/// The version of NewVim.
pub struct AppVersion;

impl AppVersion {
    /// Load the app version from env.
    pub fn load(
        pkg_version: &str,
        build_id: Option<&str>,
        commit_sha: Option<AppCommitSha>,
    ) -> Version {
        let mut version: Version = if let Ok(from_env) = env::var("ZED_APP_VERSION") {
            from_env.parse().expect("invalid ZED_APP_VERSION")
        } else {
            pkg_version.parse().expect("invalid version in Cargo.toml")
        };
        let mut pre = String::from(RELEASE_CHANNEL.dev_name());

        if let Some(build_id) = build_id {
            pre.push('.');
            pre.push_str(&build_id);
        }

        if let Some(sha) = commit_sha {
            pre.push('.');
            pre.push_str(&sha.0);
        }
        if let Ok(build) = semver::BuildMetadata::new(&pre) {
            version.build = build;
        }

        version
    }

    /// Returns the global version number.
    pub fn global(cx: &App) -> Version {
        if cx.has_global::<GlobalAppVersion>() {
            cx.global::<GlobalAppVersion>().0.clone()
        } else {
            Version::new(0, 0, 0)
        }
    }
}

/// A NewVim release channel.
#[derive(Debug, Copy, Clone, PartialEq, Eq, Default)]
pub enum ReleaseChannel {
    /// The development release channel.
    ///
    /// Used for local debug builds of NewVim.
    #[default]
    Dev,

    /// The Pre-Alpha release channel.
    PreAlpha,

    /// The Nightly release channel.
    Nightly,

    /// The Preview release channel.
    Preview,

    /// The Stable release channel.
    Stable,
}

struct GlobalReleaseChannel(ReleaseChannel);

impl Global for GlobalReleaseChannel {}

/// Initializes the release channel.
pub fn init(app_version: Version, cx: &mut App) {
    cx.set_global(GlobalAppVersion(app_version));
    cx.set_global(GlobalReleaseChannel(*RELEASE_CHANNEL))
}

/// Initializes the release channel for tests that rely on fake release channel.
pub fn init_test(app_version: Version, release_channel: ReleaseChannel, cx: &mut App) {
    cx.set_global(GlobalAppVersion(app_version));
    cx.set_global(GlobalReleaseChannel(release_channel))
}

impl ReleaseChannel {
    /// All release channels.
    pub const ALL: [ReleaseChannel; 5] = [
        ReleaseChannel::Dev,
        ReleaseChannel::PreAlpha,
        ReleaseChannel::Nightly,
        ReleaseChannel::Preview,
        ReleaseChannel::Stable,
    ];

    /// Returns the global [`ReleaseChannel`].
    pub fn global(cx: &App) -> Self {
        cx.global::<GlobalReleaseChannel>().0
    }

    /// Returns the global [`ReleaseChannel`], if one is set.
    pub fn try_global(cx: &App) -> Option<Self> {
        cx.try_global::<GlobalReleaseChannel>()
            .map(|channel| channel.0)
    }

    /// Returns whether we want to poll for updates for this [`ReleaseChannel`]
    pub fn poll_for_updates(&self) -> bool {
        !matches!(self, ReleaseChannel::Dev | ReleaseChannel::PreAlpha)
    }

    /// Returns the display name for this [`ReleaseChannel`].
    pub fn display_name(&self) -> &'static str {
        match self {
            ReleaseChannel::Dev => "NewVim Dev",
            ReleaseChannel::PreAlpha => "NewVim Pre-Alpha",
            ReleaseChannel::Nightly => "NewVim Nightly",
            ReleaseChannel::Preview => "NewVim Preview",
            ReleaseChannel::Stable => "NewVim",
        }
    }

    /// Returns the programmatic name for this [`ReleaseChannel`].
    pub fn dev_name(&self) -> &'static str {
        match self {
            ReleaseChannel::Dev => "dev",
            ReleaseChannel::PreAlpha => "pre-alpha",
            ReleaseChannel::Nightly => "nightly",
            ReleaseChannel::Preview => "preview",
            ReleaseChannel::Stable => "stable",
        }
    }

    /// Returns the application ID that's used by Wayland as application ID
    /// and WM_CLASS on X11.
    /// This also has to match the bundle identifier for NewVim on macOS.
    pub fn app_id(&self) -> &'static str {
        if cfg!(target_os = "macos") {
            return "dev.newvim.NewVim.prealpha";
        }
        match self {
            ReleaseChannel::Dev => "dev.newvim.NewVim-Dev",
            ReleaseChannel::PreAlpha => "dev.newvim.NewVim-PreAlpha",
            ReleaseChannel::Nightly => "dev.newvim.NewVim-Nightly",
            ReleaseChannel::Preview => "dev.newvim.NewVim-Preview",
            ReleaseChannel::Stable => "dev.newvim.NewVim",
        }
    }

    /// Returns the query parameter for this [`ReleaseChannel`].
    pub fn release_query_param(&self) -> Option<&'static str> {
        match self {
            Self::Dev | Self::PreAlpha => None,
            Self::Nightly => Some("nightly=1"),
            Self::Preview => Some("preview=1"),
            Self::Stable => None,
        }
    }
}

/// Error indicating that release channel string does not match any known release channel names.
#[derive(Copy, Clone, Debug, Hash, PartialEq)]
pub struct InvalidReleaseChannel;

impl FromStr for ReleaseChannel {
    type Err = InvalidReleaseChannel;

    fn from_str(channel: &str) -> Result<Self, Self::Err> {
        Ok(match channel {
            "dev" => ReleaseChannel::Dev,
            "pre-alpha" => ReleaseChannel::PreAlpha,
            "nightly" => ReleaseChannel::Nightly,
            "preview" => ReleaseChannel::Preview,
            "stable" => ReleaseChannel::Stable,
            _ => return Err(InvalidReleaseChannel),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_release_channel_is_pre_alpha() {
        assert_eq!(
            include_str!("../../newvim/RELEASE_CHANNEL").trim(),
            "pre-alpha"
        );
        if option_env!("ZED_RELEASE_CHANNEL").is_none() && env::var("ZED_RELEASE_CHANNEL").is_err()
        {
            assert_eq!(compile_time_release_channel_name(), "pre-alpha");
            assert_eq!(*RELEASE_CHANNEL_NAME, "pre-alpha");
            assert_eq!(*RELEASE_CHANNEL, ReleaseChannel::PreAlpha);
        }
    }

    #[test]
    fn release_channels_round_trip_and_pre_alpha_identity_matches() {
        for channel in ReleaseChannel::ALL {
            assert_eq!(ReleaseChannel::from_str(channel.dev_name()), Ok(channel));
        }
        assert!(ReleaseChannel::from_str("unknown").is_err());

        let pre_alpha = ReleaseChannel::PreAlpha;
        assert_eq!(pre_alpha.dev_name(), "pre-alpha");
        assert_eq!(pre_alpha.display_name(), "NewVim Pre-Alpha");
        assert!(!pre_alpha.poll_for_updates());
        assert_eq!(pre_alpha.release_query_param(), None);
        if cfg!(target_os = "macos") {
            assert_eq!(pre_alpha.app_id(), "dev.newvim.NewVim.prealpha");
        } else {
            assert_eq!(pre_alpha.app_id(), "dev.newvim.NewVim-PreAlpha");
        }

        if option_env!("ZED_RELEASE_CHANNEL").is_none()
            && env::var("ZED_RELEASE_CHANNEL").is_err()
            && env::var("ZED_APP_VERSION").is_err()
        {
            let version = AppVersion::load(
                "0.1.0",
                Some("42"),
                Some(AppCommitSha::new("abcdef1234567".to_string())),
            );
            assert_eq!(version.build.as_str(), "pre-alpha.42.abcdef1234567");
        }
    }
}
