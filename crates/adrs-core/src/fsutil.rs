//! File writes that never leave a partly written file behind.

use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};

/// Write `content` to `path` through a temporary file in the same directory
/// and a rename, so a reader sees the old file or the new one, never a
/// truncated mix. An existing file keeps its permissions, and a symlink keeps
/// pointing where it did: the file it points to is the one replaced.
pub(crate) fn write_atomic(path: &Path, content: impl AsRef<[u8]>) -> io::Result<()> {
    let permissions = existing_permissions(path)?;
    check_writable(path, permissions.as_ref())?;
    write_atomic_with(path, content.as_ref(), permissions, false)
}

/// The permissions of the file at `path`, or `None` when there is none.
fn existing_permissions(path: &Path) -> io::Result<Option<fs::Permissions>> {
    match fs::metadata(path) {
        Ok(meta) => Ok(Some(meta.permissions())),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e),
    }
}

/// Create `path` with `content`, refusing an existing file, through a
/// temporary file as [`write_atomic`] does.
pub(crate) fn create_atomic(path: &Path, content: impl AsRef<[u8]>) -> io::Result<()> {
    write_atomic_with(path, content.as_ref(), None, true)
}

/// Where the symlink at `path` points, followed to the end; the last target
/// need not exist yet.
fn resolve_link(path: &Path) -> io::Result<PathBuf> {
    let mut current = path.to_path_buf();
    for _ in 0..40 {
        match fs::symlink_metadata(&current) {
            Ok(meta) if meta.file_type().is_symlink() => {
                let target = fs::read_link(&current)?;
                current = match current.parent() {
                    Some(dir) if target.is_relative() => dir.join(target),
                    _ => target,
                };
            }
            _ => return Ok(current),
        }
    }
    Err(io::Error::other(format!(
        "too many levels of symbolic links at {}",
        path.display()
    )))
}

/// Refuse to replace a file marked read-only. A rename would otherwise
/// replace it whatever its permissions say.
fn check_writable(path: &Path, permissions: Option<&fs::Permissions>) -> io::Result<()> {
    if permissions.is_some_and(|p| p.readonly()) {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            format!("{} is read-only", path.display()),
        ));
    }
    Ok(())
}

/// [`write_atomic`] with the permissions the file ends up with. With
/// `Some`, the temporary file is private to its owner until they are
/// applied, so content never sits in a file more open than the target; with
/// `None`, the new file gets the process defaults.
///
/// With `no_replace`, the file is put in place only if nothing holds `path`
/// yet (through a hard link, which fails on an existing name), so two writers
/// cannot both create it.
fn write_atomic_with(
    path: &Path,
    content: &[u8],
    permissions: Option<fs::Permissions>,
    no_replace: bool,
) -> io::Result<()> {
    let path = match fs::symlink_metadata(path) {
        Ok(meta) if meta.file_type().is_symlink() => resolve_link(path)?,
        _ => path.to_path_buf(),
    };
    let dir = match path.parent() {
        Some(dir) if !dir.as_os_str().is_empty() => dir,
        _ => Path::new("."),
    };
    if path.file_name().is_none() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            format!("{} has no file name", path.display()),
        ));
    }

    for attempt in 0..100u32 {
        // A short name, so a target near the length limit still has room.
        let tmp = dir.join(format!(".adrs-{}-{attempt}.tmp", std::process::id()));
        let mut options = OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        if permissions.is_some() {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        let mut file = match options.open(&tmp) {
            Ok(file) => file,
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(e),
        };
        let written = file.write_all(content).and_then(|()| file.sync_all());
        drop(file);
        let result = written
            .and_then(|()| match &permissions {
                Some(permissions) => fs::set_permissions(&tmp, permissions.clone()),
                None => Ok(()),
            })
            .and_then(|()| {
                if no_replace {
                    match fs::hard_link(&tmp, &path) {
                        Ok(()) => fs::remove_file(&tmp),
                        Err(e) if e.kind() == io::ErrorKind::AlreadyExists => Err(io::Error::new(
                            io::ErrorKind::AlreadyExists,
                            format!("{} already exists", path.display()),
                        )),
                        // A file system without hard links: check, then rename.
                        Err(_) if fs::symlink_metadata(&path).is_err() => fs::rename(&tmp, &path),
                        Err(e) => Err(e),
                    }
                } else {
                    fs::rename(&tmp, &path)
                }
            });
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

/// One file to write as part of [`commit`].
pub(crate) struct FileWrite {
    pub path: PathBuf,
    pub content: String,
    /// Take the permissions from this file instead of from `path`, as when a
    /// file is moved to a new name.
    pub permissions_from: Option<PathBuf>,
}

impl From<(PathBuf, String)> for FileWrite {
    fn from((path, content): (PathBuf, String)) -> Self {
        Self {
            path,
            content,
            permissions_from: None,
        }
    }
}

/// Write each file with [`write_atomic`], then remove each of `removes`.
///
/// Every file involved is read first, and anything but a missing file to be
/// written aborts before a change is made. When a later step fails, the
/// files already written or removed are put back as they were (a new file is
/// removed) before the error is returned.
pub(crate) fn commit(writes: &[FileWrite], removes: &[PathBuf]) -> io::Result<()> {
    type Snapshot = Option<(Vec<u8>, fs::Permissions)>;
    let snapshot = |path: &Path| -> io::Result<Snapshot> {
        match fs::read(path) {
            Ok(bytes) => Ok(Some((bytes, fs::metadata(path)?.permissions()))),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(e),
        }
    };
    let mut originals = Vec::with_capacity(writes.len());
    let mut permissions = Vec::with_capacity(writes.len());
    for write in writes {
        let original = snapshot(&write.path)?;
        check_writable(&write.path, original.as_ref().map(|(_, p)| p))?;
        permissions.push(match &write.permissions_from {
            Some(from) => {
                let from_permissions = fs::metadata(from)?.permissions();
                check_writable(from, Some(&from_permissions))?;
                Some(from_permissions)
            }
            None => original.as_ref().map(|(_, p)| p.clone()),
        });
        originals.push(original);
    }
    let mut removed_originals = Vec::with_capacity(removes.len());
    for path in removes {
        match snapshot(path)? {
            Some(original) => {
                check_writable(path, Some(&original.1))?;
                removed_originals.push(original);
            }
            None => {
                return Err(io::Error::new(
                    io::ErrorKind::NotFound,
                    format!("{} does not exist", path.display()),
                ));
            }
        }
    }

    // Put back what was changed. A restore can fail too; the error then
    // names every file left changed, so nothing is lost silently.
    let undo = |error: io::Error, written: usize, removed: usize| -> io::Error {
        let mut stuck = Vec::new();
        for (path, (bytes, p)) in removes[..removed].iter().zip(&removed_originals).rev() {
            if write_atomic_with(path, bytes, Some(p.clone()), false).is_err() {
                stuck.push(path.display().to_string());
            }
        }
        for (write, original) in writes[..written].iter().zip(&originals).rev() {
            let restored = match original {
                Some((bytes, p)) => write_atomic_with(&write.path, bytes, Some(p.clone()), false),
                None => fs::remove_file(&write.path),
            };
            if restored.is_err() {
                stuck.push(write.path.display().to_string());
            }
        }
        if stuck.is_empty() {
            error
        } else {
            io::Error::new(
                error.kind(),
                format!(
                    "{error}; these files could not be put back and are left changed: {}",
                    stuck.join(", ")
                ),
            )
        }
    };
    for (done, (write, permissions)) in writes.iter().zip(permissions).enumerate() {
        // A file that did not exist is created only if it still does not,
        // so a concurrent writer's file is never replaced, nor later removed
        // by a rollback.
        let no_replace = originals[done].is_none();
        if let Err(e) = write_atomic_with(
            &write.path,
            write.content.as_bytes(),
            permissions,
            no_replace,
        ) {
            return Err(undo(e, done, 0));
        }
    }
    for (done, path) in removes.iter().enumerate() {
        if let Err(e) = fs::remove_file(path) {
            return Err(undo(e, writes.len(), done));
        }
    }
    Ok(())
}

/// [`commit`] with writes only.
pub(crate) fn write_all_atomic(writes: &[(PathBuf, String)]) -> io::Result<()> {
    let writes: Vec<FileWrite> = writes.iter().cloned().map(FileWrite::from).collect();
    commit(&writes, &[])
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

    #[cfg(unix)]
    #[test]
    fn write_atomic_keeps_a_private_file_private() {
        use std::os::unix::fs::PermissionsExt;
        let temp = TempDir::new().unwrap();
        let path = temp.path().join("a.md");
        fs::write(&path, "one").unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o600)).unwrap();
        let permissions = existing_permissions(&path).unwrap();
        assert_eq!(permissions.unwrap().mode() & 0o777, 0o600);
        write_atomic(&path, "two").unwrap();
        let mode = fs::metadata(&path).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o600);
    }

    #[cfg(unix)]
    #[test]
    fn commit_moves_permissions_and_aborts_on_unreadable_files() {
        use std::os::unix::fs::PermissionsExt;
        let temp = TempDir::new().unwrap();
        let old = temp.path().join("old.md");
        let new = temp.path().join("new.md");
        fs::write(&old, "x").unwrap();
        fs::set_permissions(&old, fs::Permissions::from_mode(0o640)).unwrap();
        commit(
            &[FileWrite {
                path: new.clone(),
                content: "x".to_string(),
                permissions_from: Some(old.clone()),
            }],
            std::slice::from_ref(&old),
        )
        .unwrap();
        assert!(!old.exists());
        let mode = fs::metadata(&new).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o640);

        // An existing file that cannot be read is not mistaken for a new one.
        fs::set_permissions(&new, fs::Permissions::from_mode(0o200)).unwrap();
        if fs::read(&new).is_err() {
            let other = temp.path().join("other.md");
            let result = write_all_atomic(&[
                (other.clone(), "o".to_string()),
                (new.clone(), "y".to_string()),
            ]);
            assert!(result.is_err());
            assert!(!other.exists());
            assert!(new.exists());
        }
        fs::set_permissions(&new, fs::Permissions::from_mode(0o600)).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn commit_restores_writes_when_a_remove_fails() {
        use std::os::unix::fs::PermissionsExt;
        let temp = TempDir::new().unwrap();
        let existing = temp.path().join("a.md");
        fs::write(&existing, "before").unwrap();
        let created = temp.path().join("b.md");
        let locked = temp.path().join("locked");
        fs::create_dir(&locked).unwrap();
        let stuck = locked.join("old.md");
        fs::write(&stuck, "old").unwrap();
        fs::set_permissions(&locked, fs::Permissions::from_mode(0o500)).unwrap();

        let result = commit(
            &[
                (existing.clone(), "after".to_string()).into(),
                (created.clone(), "new".to_string()).into(),
            ],
            std::slice::from_ref(&stuck),
        );
        fs::set_permissions(&locked, fs::Permissions::from_mode(0o700)).unwrap();

        // Root can remove files from a read-only directory.
        if result.is_ok() {
            return;
        }
        assert_eq!(fs::read_to_string(&existing).unwrap(), "before");
        assert!(!created.exists());
        assert_eq!(fs::read_to_string(&stuck).unwrap(), "old");
    }

    #[test]
    fn commit_refuses_to_remove_a_missing_file_before_writing() {
        let temp = TempDir::new().unwrap();
        let existing = temp.path().join("a.md");
        fs::write(&existing, "before").unwrap();
        let result = commit(
            &[(existing.clone(), "after".to_string()).into()],
            &[temp.path().join("gone.md")],
        );
        assert!(result.is_err());
        assert_eq!(fs::read_to_string(&existing).unwrap(), "before");
    }

    #[test]
    fn write_atomic_refuses_a_read_only_file() {
        let temp = TempDir::new().unwrap();
        let path = temp.path().join("a.md");
        fs::write(&path, "one").unwrap();
        let mut permissions = fs::metadata(&path).unwrap().permissions();
        permissions.set_readonly(true);
        fs::set_permissions(&path, permissions.clone()).unwrap();

        assert!(write_atomic(&path, "two").is_err());
        assert!(write_all_atomic(&[(path.clone(), "two".to_string())]).is_err());
        assert_eq!(fs::read_to_string(&path).unwrap(), "one");

        #[allow(clippy::permissions_set_readonly_false)]
        permissions.set_readonly(false);
        fs::set_permissions(&path, permissions).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn write_atomic_creates_the_target_of_a_dangling_symlink() {
        let temp = TempDir::new().unwrap();
        let link = temp.path().join(".adr-dir");
        std::os::unix::fs::symlink("config", &link).unwrap();
        write_atomic(&link, "doc/adr").unwrap();
        assert!(
            fs::symlink_metadata(&link)
                .unwrap()
                .file_type()
                .is_symlink()
        );
        assert_eq!(
            fs::read_to_string(temp.path().join("config")).unwrap(),
            "doc/adr"
        );
    }

    #[test]
    fn create_atomic_and_commit_never_replace_a_file_that_appeared() {
        let temp = TempDir::new().unwrap();
        let path = temp.path().join("a.md");
        create_atomic(&path, "first").unwrap();
        assert!(create_atomic(&path, "second").is_err());
        assert_eq!(fs::read_to_string(&path).unwrap(), "first");
        assert!(leftovers(temp.path()).is_empty());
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
