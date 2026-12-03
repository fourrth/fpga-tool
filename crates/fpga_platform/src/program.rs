//! Executable lookup that respects `PATHEXT` on Windows.

use std::ffi::OsStr;
use std::path::{Path, PathBuf};

/// Find an executable on the current process `PATH`.
pub fn find_program(name: &str) -> Option<PathBuf> {
    if name.contains('/') || name.contains('\\') {
        let path = PathBuf::from(name);
        return path.is_file().then_some(path);
    }
    find_in_path(name, &std::env::var_os("PATH")?)
}

/// Find an executable in an explicit `PATH` value.
pub fn find_in_path(name: &str, path: &OsStr) -> Option<PathBuf> {
    let candidates = candidate_names(name);
    for directory in std::env::split_paths(path) {
        for candidate in &candidates {
            let path = directory.join(candidate);
            if is_executable(&path) {
                return Some(path);
            }
        }
    }
    None
}

fn candidate_names(name: &str) -> Vec<String> {
    #[cfg(windows)]
    {
        // Prefer PATHEXT candidates. Vivado ships extensionless shell wrappers
        // next to the .bat launchers; executing the shell wrapper fails on Windows.
        let mut names = Vec::new();
        if Path::new(name).extension().is_none() {
            let extensions =
                std::env::var("PATHEXT").unwrap_or_else(|_| ".COM;.EXE;.BAT;.CMD".to_string());
            for extension in extensions.split(';').filter(|ext| !ext.is_empty()) {
                names.push(format!("{name}{extension}"));
            }
        }
        names.push(name.to_string());
        names
    }
    #[cfg(not(windows))]
    {
        vec![name.to_string()]
    }
}

fn is_executable(path: &Path) -> bool {
    let Ok(metadata) = std::fs::metadata(path) else {
        return false;
    };
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        metadata.is_file() && metadata.permissions().mode() & 0o111 != 0
    }
    #[cfg(not(unix))]
    {
        metadata.is_file()
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use std::fs;
    use std::os::unix::fs::PermissionsExt;

    #[cfg(unix)]
    #[test]
    fn finds_an_executable_in_path() {
        let dir = tempfile::tempdir().unwrap();
        let tool = dir.path().join("mytool");
        fs::write(&tool, b"#!/bin/sh\n").unwrap();
        let mut permissions = fs::metadata(&tool).unwrap().permissions();
        permissions.set_mode(0o755);
        fs::set_permissions(&tool, permissions).unwrap();

        let path = dir.path().as_os_str();
        assert_eq!(find_in_path("mytool", path), Some(tool));
        assert!(find_in_path("missing", path).is_none());
    }
}
