//! Downloading a signed `newvim-remote-server` archive from GitHub Releases, the way
//! Rex.app fetches servers it does not bundle. `.github/workflows/remote-server.yml`
//! publishes release `server-<server version>` with every archive, `manifest.json` (which
//! lists each archive's SHA-256) and `manifest.json.sig`, an `ssh-keygen -Y sign` signature
//! made with the key in `server_signers`. A download is used only when that signature, the
//! manifest's version and the archive's checksum all match; otherwise it is deleted.

use std::path::{Path, PathBuf};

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

/// Downloads `archive_name` for `platform_key` (such as `linux-x86_64`) into
/// `<servers_dir>/<server_version>/` and returns its path.
pub(crate) async fn download(
    platform_key: &str,
    archive_name: &str,
    server_version: &str,
    servers_dir: &Path,
) -> Result<PathBuf> {
    let base = format!("{RELEASES_URL}/server-{server_version}");
    let staging = servers_dir.join(format!(".download-{server_version}"));
    let _ = std::fs::remove_dir_all(&staging);
    std::fs::create_dir_all(&staging).with_context(|| format!("creating {}", staging.display()))?;
    let result: Result<PathBuf> = async {
        let manifest = staging.join(MANIFEST);
        let signature = staging.join(format!("{MANIFEST}.sig"));
        fetch(&format!("{base}/{MANIFEST}"), &manifest).await?;
        fetch(&format!("{base}/{MANIFEST}.sig"), &signature).await?;
        verify_signature(&manifest, &signature, ALLOWED_SIGNERS)
            .await
            .context("the server release is not signed by NewVim's release key")?;
        let sha256 = archive_sha256(&manifest, platform_key, archive_name, server_version)?;
        let archive = staging.join(archive_name);
        fetch(&format!("{base}/{archive_name}"), &archive).await?;
        check_sha256(&archive, &sha256)?;
        let dest = servers_dir.join(server_version);
        let _ = std::fs::remove_dir_all(&dest);
        std::fs::rename(&staging, &dest)
            .with_context(|| format!("moving the download to {}", dest.display()))?;
        Ok(dest.join(archive_name))
    }
    .await;
    if result.is_err() {
        let _ = std::fs::remove_dir_all(&staging);
    }
    result.with_context(|| format!("downloading {archive_name} from {base}"))
}

async fn fetch(url: &str, dest: &Path) -> Result<()> {
    let output = new_command("curl")
        .args(["--fail", "--location", "--silent", "--show-error"])
        .args(["--proto", "=https", "--max-time", "900", "--output"])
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

async fn verify_signature(file: &Path, signature: &Path, allowed_signers: &str) -> Result<()> {
    let signers = signature.with_extension("signers");
    std::fs::write(&signers, allowed_signers)?;
    let mut child = new_command("ssh-keygen")
        .args(["-Y", "verify", "-I", SIGNER, "-n", NAMESPACE, "-f"])
        .arg(&signers)
        .arg("-s")
        .arg(signature)
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .context("running ssh-keygen")?;
    // ssh-keygen reads the signed file from stdin; a manifest fits in the pipe buffer.
    let mut stdin = child.stdin.take().context("no stdin for ssh-keygen")?;
    stdin.write_all(&std::fs::read(file)?).await?;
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
fn archive_sha256(
    manifest: &Path,
    platform_key: &str,
    archive_name: &str,
    server_version: &str,
) -> Result<String> {
    let manifest: serde_json::Value = serde_json::from_slice(&std::fs::read(manifest)?)?;
    let version = manifest["server_version"].as_str();
    anyhow::ensure!(
        version == Some(server_version),
        "the release is for server version {version:?}, expected {server_version}"
    );
    let entry = &manifest["archives"][platform_key];
    anyhow::ensure!(
        entry["filename"].as_str() == Some(archive_name),
        "the release has no {archive_name} for {platform_key}"
    );
    entry["sha256"]
        .as_str()
        .map(str::to_owned)
        .context("the release lists no checksum for the archive")
}

fn check_sha256(file: &Path, expected: &str) -> Result<()> {
    let actual = format!("{:x}", Sha256::digest(std::fs::read(file)?));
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
        let verify = |signers: String| block_on(verify_signature(&manifest, &signature, &signers));

        verify(signer(&key)).unwrap();
        assert!(verify(signer(&other)).is_err());
        std::fs::write(&manifest, r#"{"server_version":"6.6.6"}"#).unwrap();
        assert!(verify(signer(&key)).is_err());
    }

    #[test]
    fn manifest_must_match_version_platform_and_checksum() {
        let dir = tempfile::tempdir().unwrap();
        let archive = dir.path().join("a.gz");
        std::fs::write(&archive, b"server").unwrap();
        let sha = format!("{:x}", Sha256::digest(b"server"));
        let manifest = dir.path().join(MANIFEST);
        std::fs::write(
            &manifest,
            format!(
                r#"{{"server_version":"1.0.0","archives":{{"linux-x86_64":{{"filename":"a.gz","sha256":"{sha}"}}}}}}"#
            ),
        )
        .unwrap();

        let found = archive_sha256(&manifest, "linux-x86_64", "a.gz", "1.0.0").unwrap();
        check_sha256(&archive, &found).unwrap();
        assert!(archive_sha256(&manifest, "linux-x86_64", "a.gz", "2.0.0").is_err());
        assert!(archive_sha256(&manifest, "linux-aarch64", "a.gz", "1.0.0").is_err());
        std::fs::write(&archive, b"tampered").unwrap();
        assert!(check_sha256(&archive, &found).is_err());
    }
}
