//! Downloading a signed `newvim-remote-server` archive from GitHub Releases, the way
//! Rex.app fetches servers it does not bundle. `.github/workflows/remote-server.yml`
//! publishes release `server-<server version>` with every archive, `manifest.json` (which
//! lists each archive's SHA-256) and `manifest.json.sig`, an `ssh-keygen -Y sign` signature
//! made with the key in `server_signers`. An archive is used only when that signature, the
//! manifest's version and channel, and the archive's checksum all match. The check runs again
//! on every use of a cached copy, so a file changed in the data folder is not trusted.

use std::{
    io,
    path::{Path, PathBuf},
};

use anyhow::{Context as _, Result};
use futures::AsyncWriteExt as _;
use sha2::{Digest as _, Sha256};
use util::command::{Stdio, new_command};

const RELEASES_URL: &str = "https://github.com/GabrielRShamir/newvim-macos/releases/download";
/// `ssh-keygen -Y` signer identity and namespace; CI signs with the same two values.
const SIGNER: &str = "newvim-release";
const NAMESPACE: &str = "newvim-remote-server";
const ALLOWED_SIGNERS: &str = include_str!("server_signers");
pub(crate) const MANIFEST: &str = "manifest.json";

pub(crate) struct Release<'a> {
    /// Such as `linux-x86_64`.
    pub platform_key: &'a str,
    pub archive_name: &'a str,
    pub server_version: &'a str,
    /// `ReleaseChannel::dev_name`, which `manifest.json` records as `channel`.
    pub channel: &'a str,
}

/// The verified archive for `release`, from `<servers_dir>/<server_version>/` or else
/// downloaded into it.
pub(crate) async fn get(release: &Release<'_>, servers_dir: &Path) -> Result<PathBuf> {
    let dest = servers_dir.join(release.server_version);
    if let Ok(path) = verify_dir(&dest, release).await {
        return Ok(path);
    }
    let base = format!("{RELEASES_URL}/server-{}", release.server_version);
    download(release, &base, servers_dir, &dest)
        .await
        .with_context(|| format!("downloading {} from {base}", release.archive_name))
}

async fn download(
    release: &Release<'_>,
    base: &str,
    servers_dir: &Path,
    dest: &Path,
) -> Result<PathBuf> {
    std::fs::create_dir_all(servers_dir)
        .with_context(|| format!("creating {}", servers_dir.display()))?;
    // Each attempt stages privately, so parallel connections never touch each other's files;
    // the folder is deleted when dropped, including after a failed check.
    let staging = tempfile::tempdir_in(servers_dir)?;
    let signature_name = format!("{MANIFEST}.sig");
    // Small files are capped before they are verified.
    fetch(
        &format!("{base}/{MANIFEST}"),
        &staging.path().join(MANIFEST),
        Some(1 << 20),
    )
    .await?;
    fetch(
        &format!("{base}/{signature_name}"),
        &staging.path().join(&signature_name),
        Some(1 << 20),
    )
    .await?;
    fetch(
        &format!("{base}/{}", release.archive_name),
        &staging.path().join(release.archive_name),
        None,
    )
    .await?;
    verify_dir(staging.path(), release).await?;
    // Other platforms' archives in `dest` stay; rename replaces files atomically, so an
    // upload already reading an older copy keeps its open file.
    std::fs::create_dir_all(dest).with_context(|| format!("creating {}", dest.display()))?;
    for name in [release.archive_name, &signature_name, MANIFEST] {
        std::fs::rename(staging.path().join(name), dest.join(name))
            .with_context(|| format!("moving {name} to {}", dest.display()))?;
    }
    Ok(dest.join(release.archive_name))
}

/// Checks the signature, manifest and checksum of the archive in `dir`.
async fn verify_dir(dir: &Path, release: &Release<'_>) -> Result<PathBuf> {
    let manifest = std::fs::read(dir.join(MANIFEST))?;
    verify_signature(
        &manifest,
        &dir.join(format!("{MANIFEST}.sig")),
        ALLOWED_SIGNERS,
    )
    .await
    .context("the server release is not signed by NewVim's release key")?;
    let sha256 = archive_sha256(&manifest, release)?;
    let archive = dir.join(release.archive_name);
    check_sha256(&archive, &sha256)?;
    Ok(archive)
}

async fn fetch(url: &str, dest: &Path, max_bytes: Option<u64>) -> Result<()> {
    let mut command = new_command("curl");
    command
        .args(["--fail", "--location", "--silent", "--show-error"])
        .args(["--proto", "=https", "--max-time", "900"]);
    if let Some(max_bytes) = max_bytes {
        command.arg("--max-filesize").arg(max_bytes.to_string());
    }
    let output = command
        .arg("--output")
        .arg(dest)
        .arg(url)
        .output()
        .await
        .context("running curl")?;
    anyhow::ensure!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr).trim()
    );
    Ok(())
}

/// Verifies `message` itself, so the bytes checked are the bytes later parsed.
async fn verify_signature(message: &[u8], signature: &Path, allowed_signers: &str) -> Result<()> {
    let signers = tempfile::NamedTempFile::new()?;
    std::fs::write(signers.path(), allowed_signers)?;
    let mut child = new_command("ssh-keygen")
        .args(["-Y", "verify", "-I", SIGNER, "-n", NAMESPACE, "-f"])
        .arg(signers.path())
        .arg("-s")
        .arg(signature)
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .context("running ssh-keygen")?;
    // ssh-keygen reads the signed file from stdin; a manifest fits in the pipe buffer.
    let mut stdin = child.stdin.take().context("no stdin for ssh-keygen")?;
    stdin.write_all(message).await?;
    drop(stdin);
    let output = child.output().await?;
    anyhow::ensure!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr).trim()
    );
    Ok(())
}

/// The checksum the signed manifest records for this platform's archive.
fn archive_sha256(manifest: &[u8], release: &Release<'_>) -> Result<String> {
    let manifest: serde_json::Value = serde_json::from_slice(manifest)?;
    for (field, expected) in [
        ("server_version", release.server_version),
        ("channel", release.channel),
    ] {
        let found = manifest[field].as_str();
        anyhow::ensure!(
            found == Some(expected),
            "the release's {field} is {found:?}, expected {expected}"
        );
    }
    let entry = &manifest["archives"][release.platform_key];
    anyhow::ensure!(
        entry["filename"].as_str() == Some(release.archive_name),
        "the release has no {} for {}",
        release.archive_name,
        release.platform_key
    );
    entry["sha256"]
        .as_str()
        .map(str::to_owned)
        .context("the release lists no checksum for the archive")
}

fn check_sha256(file: &Path, expected: &str) -> Result<()> {
    let mut hasher = Sha256::new();
    io::copy(&mut std::fs::File::open(file)?, &mut hasher)?;
    let actual = format!("{:x}", hasher.finalize());
    anyhow::ensure!(
        actual.eq_ignore_ascii_case(expected),
        "checksum mismatch: got {actual}, expected {expected}"
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use futures::executor::block_on;

    fn ssh_keygen(args: &[&str]) -> bool {
        let mut command = new_command("ssh-keygen");
        command
            .args(args)
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        block_on(command.status()).unwrap().success()
    }

    #[test]
    fn bundled_signer_is_an_ed25519_key() {
        assert!(ALLOWED_SIGNERS.starts_with(&format!("{SIGNER} ssh-ed25519 ")));
    }

    #[test]
    fn signature_must_come_from_the_allowed_key() {
        let dir = tempfile::tempdir().unwrap();
        let key = dir.path().join("key");
        let other = dir.path().join("other");
        for path in [&key, &other] {
            let path = path.to_str().unwrap();
            assert!(ssh_keygen(&["-q", "-t", "ed25519", "-N", "", "-f", path]));
        }
        let manifest = dir.path().join(MANIFEST);
        std::fs::write(&manifest, r#"{"server_version":"1.0.0"}"#).unwrap();
        let (key_path, manifest_path) = (key.to_str().unwrap(), manifest.to_str().unwrap());
        assert!(ssh_keygen(&[
            "-Y",
            "sign",
            "-n",
            NAMESPACE,
            "-f",
            key_path,
            manifest_path
        ]));
        let signature = dir.path().join(format!("{MANIFEST}.sig"));
        let signer = |path: &Path| {
            let public = std::fs::read_to_string(path.with_extension("pub")).unwrap();
            format!("{SIGNER} {public}")
        };
        let signed = std::fs::read(&manifest).unwrap();
        let verify = |message: &[u8], signers: String| {
            block_on(verify_signature(message, &signature, &signers))
        };

        verify(&signed, signer(&key)).unwrap();
        assert!(verify(&signed, signer(&other)).is_err());
        assert!(verify(br#"{"server_version":"6.6.6"}"#, signer(&key)).is_err());
    }

    #[test]
    fn manifest_must_match_version_channel_platform_and_checksum() {
        let dir = tempfile::tempdir().unwrap();
        let archive = dir.path().join("a.gz");
        std::fs::write(&archive, b"server").unwrap();
        let sha = format!("{:x}", Sha256::digest(b"server"));
        let manifest = format!(
            r#"{{"server_version":"1.0.0","channel":"stable","archives":{{"linux-x86_64":{{"filename":"a.gz","sha256":"{sha}"}}}}}}"#
        );
        let manifest = manifest.as_bytes();
        let release = Release {
            platform_key: "linux-x86_64",
            archive_name: "a.gz",
            server_version: "1.0.0",
            channel: "stable",
        };

        let found = archive_sha256(manifest, &release).unwrap();
        check_sha256(&archive, &found).unwrap();
        for wrong in [
            Release {
                server_version: "2.0.0",
                ..release
            },
            Release {
                channel: "preview",
                ..release
            },
            Release {
                platform_key: "linux-aarch64",
                ..release
            },
        ] {
            assert!(archive_sha256(manifest, &wrong).is_err());
        }
        std::fs::write(&archive, b"tampered").unwrap();
        assert!(check_sha256(&archive, &found).is_err());
    }
}
