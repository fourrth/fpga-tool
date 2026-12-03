//! Cross-platform path helpers.

use std::io;
use std::path::{Path, PathBuf};

/// Absolute path without Windows `\\?\` verbatim prefixes.
///
/// Vivado/Tcl does not consistently accept verbatim paths, so the Windows
/// prefix is removed after making the path absolute.
pub fn absolute_path(path: &Path) -> io::Result<PathBuf> {
    let absolute = std::path::absolute(path)?;
    Ok(strip_verbatim(absolute))
}

/// Path formatted for Tcl scripts. Windows separators become `/`.
pub fn tcl_path(path: &Path) -> String {
    path.to_string_lossy().replace('\\', "/")
}

#[cfg(windows)]
fn strip_verbatim(path: PathBuf) -> PathBuf {
    let text = path.to_string_lossy();
    if let Some(rest) = text.strip_prefix(r"\\?\UNC\") {
        PathBuf::from(format!(r"\\{rest}"))
    } else if let Some(rest) = text.strip_prefix(r"\\?\") {
        PathBuf::from(rest)
    } else {
        path
    }
}

#[cfg(not(windows))]
fn strip_verbatim(path: PathBuf) -> PathBuf {
    path
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tcl_path_uses_forward_slashes() {
        assert_eq!(
            tcl_path(Path::new(r"C:\Users\demo\rtl\top.sv")),
            "C:/Users/demo/rtl/top.sv"
        );
        assert_eq!(
            tcl_path(Path::new("/home/demo/rtl/top.sv")),
            "/home/demo/rtl/top.sv"
        );
    }

    #[test]
    fn absolute_path_is_absolute() {
        let path = absolute_path(Path::new(".")).expect("absolute path");
        assert!(path.is_absolute());
    }
}
