use std::{
    ffi::OsStr,
    fs, io,
    os::unix::{ffi::OsStrExt as _, fs::PermissionsExt as _},
    path::Path,
};

use rustix::fd::AsFd;
use rustix::fs::{self as unix, AtFlags, CWD, Dir, FileType, Mode, OFlags, RenameFlags, Stat};
use rustix::io::Errno;

use super::{Level, MANIFEST, read_extension, scan};

/// Copies and validates a data-only extension, then publishes it and returns its manifest ID.
pub fn install(source: &Path, extensions_dir: &Path) -> io::Result<String> {
    let flags = OFlags::RDONLY | OFlags::CLOEXEC | OFlags::NOFOLLOW;
    let source = unix::open(source, flags | OFlags::DIRECTORY, Mode::empty())?;
    match unix::statat(&source, MANIFEST, AtFlags::SYMLINK_NOFOLLOW) {
        Ok(stat) if FileType::from_raw_mode(stat.st_mode) == FileType::RegularFile => {}
        Ok(_) | Err(Errno::NOENT) => {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                format!("Choose a folder that contains a regular {MANIFEST} file"),
            ));
        }
        Err(error) => return Err(error.into()),
    }
    fs::create_dir_all(extensions_dir)?;
    // The scanner skips hidden directories, and a rename needs the same volume.
    let staging = tempfile::Builder::new()
        .prefix(".install-")
        .permissions(fs::Permissions::from_mode(0o700))
        .tempdir_in(extensions_dir)?;
    let stage = staging.path().join("extension");
    fs::create_dir(&stage)?;
    let staging_stat = unix::stat(staging.path())?;
    copy_directory(&source, &stage, &staging_stat)?;

    let extension = read_extension(&stage)
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;
    if let Level::Code(reason) = extension.level {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!("`{reason}` requires code extension support"),
        ));
    }
    let id = &extension.id;
    if id.is_empty()
        || id.starts_with('.')
        || id.contains(['/', '\\'])
        || id.chars().any(char::is_control)
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!("Invalid extension ID {id:?}"),
        ));
    }
    if scan(extensions_dir)?
        .extensions
        .iter()
        .any(|installed| installed.id == *id)
    {
        return Err(io::Error::new(
            io::ErrorKind::AlreadyExists,
            format!("An extension with ID {id:?} is already installed"),
        ));
    }

    let destination = extensions_dir.join(id);
    unix::renameat_with(CWD, &stage, CWD, &destination, RenameFlags::NOREPLACE).map_err(
        |error| {
            io::Error::new(
                io::Error::from(error).kind(),
                format!("{}: {error}", destination.display()),
            )
        },
    )?;
    Ok(extension.id)
}

fn copy_directory(source: &impl AsFd, destination: &Path, staging: &Stat) -> io::Result<()> {
    for entry in Dir::read_from(source)? {
        let entry = entry?;
        let name = entry.file_name();
        if matches!(name.to_bytes(), b"." | b"..") {
            continue;
        }
        let stat = unix::statat(source, name, AtFlags::SYMLINK_NOFOLLOW)?;
        if (stat.st_dev, stat.st_ino) == (staging.st_dev, staging.st_ino) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "The selected folder contains the extensions directory",
            ));
        }
        let destination = destination.join(OsStr::from_bytes(name.to_bytes()));
        let flags = OFlags::RDONLY | OFlags::CLOEXEC | OFlags::NOFOLLOW | OFlags::NONBLOCK;
        match FileType::from_raw_mode(stat.st_mode) {
            FileType::Directory => {
                let child = unix::openat(source, name, flags | OFlags::DIRECTORY, Mode::empty())?;
                fs::create_dir(&destination)?;
                copy_directory(&child, &destination, staging)?;
            }
            FileType::RegularFile => {
                let mut file = fs::File::from(unix::openat(source, name, flags, Mode::empty())?);
                if !file.metadata()?.is_file() {
                    return Err(io::Error::new(
                        io::ErrorKind::InvalidData,
                        "Source changed during installation",
                    ));
                }
                io::copy(&mut file, &mut fs::File::create_new(destination)?)?;
            }
            _ => {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    format!(
                        "Extensions must contain only regular files and folders ({:?} is neither)",
                        name.to_string_lossy()
                    ),
                ));
            }
        }
    }
    Ok(())
}
