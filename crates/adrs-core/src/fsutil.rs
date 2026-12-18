//! File writes that never leave a partly written file behind.

use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};

/// Write `content` to `path` through a temporary file in the same directory
/// and a rename, so a reader sees the old file or the new one, never a
/// truncated mix. An existing file keeps its permissions, and a symlink keeps
/// pointing where it did: the file it points to is the one replaced.
pub(crate) fn write_atomic(path: &Path, content: impl AsRef<[u8]>) -> io::Result<()> {
    let path = match fs::symlink_metadata(path) {
        Ok(meta) if meta.file_type().is_symlink() => fs::canonicalize(path)?,
        _ => path.to_path_buf(),
    };
    let dir = match path.parent() {
        Some(dir) if !dir.as_os_str().is_empty() => dir,
        _ => Path::new("."),
    };
    let name = path.file_name().ok_or_else(|| {
        io::Error::new(
            io::ErrorKind::InvalidInput,
            format!("{} has no file name", path.display()),
        )
    })?;
    let permissions = fs::metadata(&path).ok().map(|meta| meta.permissions());

    for attempt in 0..100u32 {
        let mut tmp_name = std::ffi::OsString::from(".");
        tmp_name.push(name);
        tmp_name.push(format!(".{}-{attempt}.tmp", std::process::id()));
        let tmp = dir.join(tmp_name);
        let mut file = match OpenOptions::new().write(true).create_new(true).open(&tmp) {
            Ok(file) => file,
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(e),
        };
        let written = file
            .write_all(content.as_ref())
            .and_then(|()| file.sync_all());
        drop(file);
        let result = written
            .and_then(|()| match &permissions {
                Some(permissions) => fs::set_permissions(&tmp, permissions.clone()),
                None => Ok(()),
            })
            .and_then(|()| fs::rename(&tmp, &path));
        if result.is_err() {
            let _ = fs::remove_file(&tmp);
        }
        return result;
    }
    Err(io::Error::new(
        io::ErrorKind::AlreadyExists,
        format!(
            "could not create a temporary file next to {}",
            path.display()
        ),
    ))
}

/// Write each file with [`write_atomic`]. When one write fails, the files
/// already written are put back as they were (or removed, if they did not
/// exist) before the error is returned.
pub(crate) fn write_all_atomic(writes: &[(PathBuf, String)]) -> io::Result<()> {
    let originals: Vec<Option<Vec<u8>>> =
        writes.iter().map(|(path, _)| fs::read(path).ok()).collect();
    for (done, (path, content)) in writes.iter().enumerate() {
        if let Err(e) = write_atomic(path, content) {
            for ((path, _), original) in writes[..done].iter().zip(&originals).rev() {
                let _ = match original {
                    Some(bytes) => write_atomic(path, bytes),
                    None => fs::remove_file(path),
                };
            }
            return Err(e);
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::TempDir;

    fn leftovers(dir: &Path) -> Vec<String> {
        fs::read_dir(dir)
            .unwrap()
            .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
            .filter(|name| name.ends_with(".tmp"))
            .collect()
    }

    #[test]
    fn write_atomic_creates_and_replaces() {
        let temp = TempDir::new().unwrap();
        let path = temp.path().join("a.md");
        write_atomic(&path, "one").unwrap();
        write_atomic(&path, "two").unwrap();
        assert_eq!(fs::read_to_string(&path).unwrap(), "two");
        assert!(leftovers(temp.path()).is_empty());
    }

    #[cfg(unix)]
    #[test]
    fn write_atomic_keeps_permissions_and_symlinks() {
        use std::os::unix::fs::PermissionsExt;
        let temp = TempDir::new().unwrap();
        let path = temp.path().join("a.md");
        fs::write(&path, "one").unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o640)).unwrap();
        let link = temp.path().join("link.md");
        std::os::unix::fs::symlink(&path, &link).unwrap();

        write_atomic(&link, "two").unwrap();

        assert!(
            fs::symlink_metadata(&link)
                .unwrap()
                .file_type()
                .is_symlink()
        );
        assert_eq!(fs::read_to_string(&path).unwrap(), "two");
        let mode = fs::metadata(&path).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o640);
    }

    #[test]
    fn write_all_atomic_restores_earlier_files_on_failure() {
        let temp = TempDir::new().unwrap();
        let existing = temp.path().join("a.md");
        let created = temp.path().join("b.md");
        fs::write(&existing, "before").unwrap();
        let unwritable = temp.path().join("missing-dir").join("c.md");

        let result = write_all_atomic(&[
            (existing.clone(), "after".to_string()),
            (created.clone(), "new".to_string()),
            (unwritable, "never".to_string()),
        ]);

        assert!(result.is_err());
        assert_eq!(fs::read_to_string(&existing).unwrap(), "before");
        assert!(!created.exists());
        assert!(leftovers(temp.path()).is_empty());
    }
}
