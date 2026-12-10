//! Refuse to open the live workspace on a network drive, removable drive or sync folder.

use std::path::{Component, Path};

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum LocationError {
    #[error("{0} is inside a cloud-sync folder ({1}); move the data folder to a local disk first")]
    SyncFolder(String, String),
    #[error("{0} is on a network drive; move the data folder to a local disk first")]
    Network(String),
    #[error("{0} is on a removable drive; move the data folder to a local disk first")]
    Removable(String),
}

const SYNC_MARKERS: &[&str] = &[
    "dropbox",
    "onedrive",
    "google drive",
    "googledrive",
    "my drive",
    "nextcloud",
    "mobile documents", // iCloud Drive
    "icloud drive",
    "iclouddrive",
    "owncloud",
    "pcloud",
    "sync",
];

/// Component-name based sync folder detection (case-insensitive).
pub fn sync_folder_marker(path: &Path) -> Option<String> {
    for c in path.components() {
        if let Component::Normal(name) = c {
            let n = name.to_string_lossy().to_lowercase();
            for m in SYNC_MARKERS {
                let hit = if *m == "sync" {
                    n == "sync"
                } else {
                    n == *m || n.starts_with(&format!("{m} ")) || n.starts_with(&format!("{m}-"))
                };
                if hit {
                    return Some(name.to_string_lossy().into_owned());
                }
            }
        }
    }
    None
}

pub fn check_location(path: &Path) -> Result<(), LocationError> {
    let shown = path.display().to_string();
    if let Some(m) = sync_folder_marker(path) {
        return Err(LocationError::SyncFolder(shown, m));
    }
    platform::check(path, &shown)
}

#[cfg(target_os = "linux")]
mod platform {
    use super::*;

    const NETWORK_FS: &[&str] = &[
        "nfs",
        "nfs4",
        "cifs",
        "smb3",
        "smbfs",
        "sshfs",
        "fuse.sshfs",
        "9p",
        "afs",
        "ceph",
        "glusterfs",
        "fuse.rclone",
        "davfs",
        "fuse.davfs",
    ];

    pub fn check(path: &Path, shown: &str) -> Result<(), LocationError> {
        let real = canonical_existing(path);
        if let Ok(mounts) = std::fs::read_to_string("/proc/mounts") {
            if let Some(fstype) = fstype_for(&mounts, &real) {
                if NETWORK_FS.contains(&fstype.as_str()) {
                    return Err(LocationError::Network(shown.to_string()));
                }
            }
        }
        if real.starts_with("/media/") || real.starts_with("/run/media/") {
            return Err(LocationError::Removable(shown.to_string()));
        }
        Ok(())
    }

    fn canonical_existing(path: &Path) -> std::path::PathBuf {
        let mut p = path.to_path_buf();
        loop {
            if let Ok(c) = p.canonicalize() {
                return c;
            }
            if !p.pop() {
                return path.to_path_buf();
            }
        }
    }

    /// Filesystem type of the longest mount point that is a prefix of `path`.
    pub fn fstype_for(mounts: &str, path: &Path) -> Option<String> {
        let mut best: Option<(usize, String)> = None;
        for line in mounts.lines() {
            let mut it = line.split_whitespace();
            let (_dev, mp, fs) = (it.next()?, it.next()?, it.next()?);
            let mp = mp.replace("\\040", " ");
            if path.starts_with(&mp) {
                let len = mp.len();
                if best.as_ref().is_none_or(|(l, _)| len >= *l) {
                    best = Some((len, fs.to_string()));
                }
            }
        }
        best.map(|(_, f)| f)
    }
}

#[cfg(target_os = "macos")]
mod platform {
    use super::*;
    pub fn check(path: &Path, shown: &str) -> Result<(), LocationError> {
        // /Volumes/<name> holds external and network volumes.
        if path.starts_with("/Volumes") && !path.starts_with("/Volumes/Macintosh HD") {
            return Err(LocationError::Removable(shown.to_string()));
        }
        Ok(())
    }
}

#[cfg(windows)]
mod platform {
    use super::*;
    pub fn check(path: &Path, shown: &str) -> Result<(), LocationError> {
        let s = path.to_string_lossy();
        if s.starts_with("\\\\") && !s.starts_with("\\\\?\\") || s.starts_with("\\\\?\\UNC\\") {
            return Err(LocationError::Network(shown.to_string()));
        }
        // TODO: GetDriveTypeW for mapped network / removable drive letters.
        Ok(())
    }
}

#[cfg(not(any(target_os = "linux", target_os = "macos", windows)))]
mod platform {
    use super::*;
    pub fn check(_path: &Path, _shown: &str) -> Result<(), LocationError> {
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sync_folders_refused() {
        for p in [
            "/home/u/Dropbox/books",
            "/home/u/OneDrive - Acme/books",
            "C:/Users/u/Google Drive/x",
            "/home/u/Nextcloud/x",
            "/Users/u/Library/Mobile Documents/com~apple~CloudDocs/x",
        ] {
            assert!(
                matches!(
                    check_location(Path::new(p)),
                    Err(LocationError::SyncFolder(..))
                ),
                "{p}"
            );
        }
    }

    #[test]
    fn normal_folder_ok() {
        assert!(sync_folder_marker(Path::new(
            "/home/u/.local/share/com.ecombites.oms/workspace"
        ))
        .is_none());
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn network_mount_detected() {
        let mounts = "/dev/sda1 / ext4 rw 0 0\nsrv:/x /mnt/share nfs4 rw 0 0\n";
        assert_eq!(
            platform::fstype_for(mounts, Path::new("/mnt/share/a")).as_deref(),
            Some("nfs4")
        );
        assert_eq!(
            platform::fstype_for(mounts, Path::new("/home/u")).as_deref(),
            Some("ext4")
        );
    }
}
