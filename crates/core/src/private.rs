//! Folders and files only the user may open: the daemon's runtime folder,
//! frozen frames, the audit log, approvals and restore tokens.
//!
//! On Unix they get modes 0700 and 0600. On Windows nothing more is set:
//! they live in the user's profile, whose permissions already shut other
//! users out (D113).

use std::fs::{DirBuilder, OpenOptions};
use std::io;
use std::path::Path;

#[cfg(unix)]
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt, PermissionsExt};

/// Creates `dir` and any missing parents, with mode 0700 for those it creates.
pub fn create_dir_all(dir: &Path) -> io::Result<()> {
    let mut builder = DirBuilder::new();
    builder.recursive(true);
    #[cfg(unix)]
    builder.mode(0o700);
    builder.create(dir)
}

/// Like [`create_dir_all`], and also sets 0700 on `dir` if it already existed.
pub fn create_dir_secured(dir: &Path) -> io::Result<()> {
    create_dir_all(dir)?;
    secure(dir, 0o700)
}

/// Options for writing a file: new files get mode 0600.
pub fn file_options() -> OpenOptions {
    #[allow(unused_mut)]
    let mut options = OpenOptions::new();
    #[cfg(unix)]
    options.mode(0o600);
    options
}

/// Sets mode 0600 on an existing file.
pub fn secure_file(path: &Path) -> io::Result<()> {
    secure(path, 0o600)
}

fn secure(path: &Path, mode: u32) -> io::Result<()> {
    #[cfg(unix)]
    {
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode))
    }
    #[cfg(not(unix))]
    {
        let _ = (path, mode);
        Ok(())
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use std::fs;
    use std::io::Write;

    fn mode(path: &Path) -> u32 {
        fs::metadata(path).unwrap().permissions().mode() & 0o777
    }

    #[test]
    fn folders_and_files_are_private() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path().join("a/b");
        create_dir_all(&dir).unwrap();
        assert_eq!(mode(&dir), 0o700);
        assert_eq!(mode(&tmp.path().join("a")), 0o700);

        let file = dir.join("f");
        file_options().create(true).write(true).open(&file).unwrap().write_all(b"x").unwrap();
        assert_eq!(mode(&file), 0o600);

        let open = tmp.path().join("open");
        fs::create_dir(&open).unwrap();
        fs::set_permissions(&open, fs::Permissions::from_mode(0o755)).unwrap();
        create_dir_secured(&open).unwrap();
        assert_eq!(mode(&open), 0o700, "an existing folder is tightened");
    }
}
