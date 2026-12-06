//! Folders and files that only this user may open: the data folder, the clipboard history, the log, a backup, the portal tokens. On Linux
//! a home folder is often readable by every other user, and a file made with the default mode (0644) is then too. Windows keeps a profile
//! to its owner already, so there these do the plain thing.

use std::io::{self, Write};
use std::path::Path;

/// Makes the folder (and any parent that is missing) for this user alone, and tightens one that was there already with a wider mode.
pub fn dir(path: &Path) -> io::Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        std::fs::DirBuilder::new().recursive(true).mode(0o700).create(path)?;
        tighten(path, 0o700);
        Ok(())
    }
    #[cfg(not(unix))]
    std::fs::create_dir_all(path)
}

/// Writes the file as the owner's alone, also when it was there before with a wider mode.
pub fn write(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create(true).truncate(true);
    for_owner(&mut options);
    let mut file = options.open(path)?;
    file.write_all(bytes)?;
    tighten(path, 0o600);
    Ok(())
}

/// Makes `options` create a file for the owner alone (the mode only counts for a file that is new, see [`tighten`]).
pub fn for_owner(#[allow(unused_variables)] options: &mut std::fs::OpenOptions) {
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
}

/// Takes the access of group and others away from an existing file, for one that an older version made. Nothing happens when it is not
/// there, or when it is not wider than the owner's already.
pub fn tighten_file(path: &Path) {
    tighten(path, 0o600);
}

#[cfg(unix)]
fn tighten(path: &Path, mode: u32) {
    use std::os::unix::fs::PermissionsExt;
    let Ok(meta) = std::fs::metadata(path) else { return };
    if meta.permissions().mode() & 0o077 != 0 {
        let _ = std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode));
    }
}

#[cfg(not(unix))]
fn tighten(_: &Path, _: u32) {}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    fn mode(path: &Path) -> u32 {
        std::fs::metadata(path).unwrap().permissions().mode() & 0o777
    }

    fn scratch(name: &str) -> std::path::PathBuf {
        let base = std::env::temp_dir().join(format!("tandem-ownonly-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        base
    }

    #[test]
    fn a_new_folder_and_file_are_the_owners_alone() {
        let base = scratch("new");
        let folder = base.join("data");
        dir(&folder).unwrap();
        assert_eq!(mode(&folder), 0o700);
        let file = folder.join("history.json");
        write(&file, b"[]").unwrap();
        assert_eq!(mode(&file), 0o600);
        assert_eq!(std::fs::read(&file).unwrap(), b"[]");
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn a_wider_folder_and_file_are_tightened() {
        let base = scratch("old");
        std::fs::create_dir_all(&base).unwrap();
        std::fs::set_permissions(&base, std::fs::Permissions::from_mode(0o755)).unwrap();
        let file = base.join("tandem.log");
        std::fs::write(&file, b"old").unwrap();
        std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o644)).unwrap();
        dir(&base).unwrap();
        assert_eq!(mode(&base), 0o700);
        tighten_file(&file);
        assert_eq!(mode(&file), 0o600);
        // Written over: the old content goes, the mode stays tight.
        std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o644)).unwrap();
        write(&file, b"new").unwrap();
        assert_eq!((mode(&file), std::fs::read(&file).unwrap()), (0o600, b"new".to_vec()));
        // A file that is not there is no trouble.
        tighten_file(&base.join("none"));
        let _ = std::fs::remove_dir_all(&base);
    }
}
