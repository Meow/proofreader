//! Path text as proofreader shows and matches it: directories separated by `/` on every platform.
//!
//! A Windows path separates directories with `\` or `/`; in a Unix path `\` is an ordinary
//! character of a file name. The functions here take the [`PathStyle`] of the text they work on,
//! so that the Windows rules can be applied (and tested) on any platform while Unix text keeps
//! every `\` it has.

use std::borrow::Cow;
use std::path::{Path, PathBuf};

/// How a path is written: with `\` as a second separator and drive or share prefixes
/// (`Windows`), or with `/` as the only separator (`Unix`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PathStyle {
    /// `/` separates directories; `\` belongs to file names.
    Unix,
    /// `\` and `/` separate directories; absolute paths start with a drive (`D:/`) or a share
    /// (`//server/share`).
    Windows,
}

impl PathStyle {
    /// The style of the platform proofreader runs on.
    pub const NATIVE: PathStyle = if cfg!(windows) {
        PathStyle::Windows
    } else {
        PathStyle::Unix
    };

    /// `text` with its separators written as `/`: every `\` of a Windows path becomes `/`, and a
    /// Unix path is returned as it is.
    pub fn slashed(self, text: &str) -> Cow<'_, str> {
        match self {
            PathStyle::Windows if text.contains('\\') => Cow::Owned(text.replace('\\', "/")),
            _ => Cow::Borrowed(text),
        }
    }

    /// Whether the slashed `text` is an absolute path: `/a` on Unix; `D:/a` or `//server/share`
    /// on Windows, where `/a` is relative to the drive of the working directory.
    pub fn is_absolute(self, text: &str) -> bool {
        match self {
            PathStyle::Unix => text.starts_with('/'),
            PathStyle::Windows => {
                text.starts_with("//") || (has_drive(text) && text.as_bytes().get(2) == Some(&b'/'))
            }
        }
    }

    /// The drive (`D:`) or share (`//server/share`) at the start of the slashed `text`, which a
    /// Windows path starting with a single `/` is resolved against; empty for a Unix path and for
    /// a Windows path without one.
    pub fn root_prefix(self, text: &str) -> &str {
        if self == PathStyle::Unix {
            return "";
        }
        if let Some(rest) = text.strip_prefix("//") {
            let end = rest
                .match_indices('/')
                .nth(1)
                .map_or(text.len(), |(index, _)| index + 2);
            return &text[..end];
        }
        if has_drive(text) { &text[..2] } else { "" }
    }
}

/// Whether `text` starts with a drive letter and a colon (`D:`).
fn has_drive(text: &str) -> bool {
    let bytes = text.as_bytes();
    bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':'
}

/// The text proofreader prints for `path`: its directories separated by `/`.
pub fn shown(path: &Path) -> String {
    PathStyle::NATIVE
        .slashed(&path.to_string_lossy())
        .into_owned()
}

/// `path` with its directories separated by `/`, for reports: the same path on Unix, and on
/// Windows a path whose text is [`shown`].
pub fn shown_path(path: &Path) -> PathBuf {
    match PathStyle::NATIVE.slashed(&path.to_string_lossy()) {
        Cow::Borrowed(_) => path.to_path_buf(),
        Cow::Owned(text) => PathBuf::from(text),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_windows_paths_change_their_separators() {
        assert_eq!(
            PathStyle::Windows.slashed(r"D:\a\proofreader/nested"),
            "D:/a/proofreader/nested"
        );
        assert_eq!(
            PathStyle::Windows.slashed(r"\\server\share\x.lua"),
            "//server/share/x.lua"
        );
        assert!(matches!(
            PathStyle::Windows.slashed("lib/a.lua"),
            Cow::Borrowed("lib/a.lua")
        ));
        assert!(matches!(
            PathStyle::Unix.slashed(r"lib/a\b.lua"),
            Cow::Borrowed(r"lib/a\b.lua")
        ));
    }

    #[test]
    fn absolute_paths_by_style() {
        let windows = PathStyle::Windows;
        assert!(windows.is_absolute("D:/a"));
        assert!(windows.is_absolute("d:/"));
        assert!(windows.is_absolute("//server/share/a"));
        assert!(!windows.is_absolute("/a"));
        assert!(!windows.is_absolute("D:a"));
        assert!(!windows.is_absolute("a/b"));
        assert!(!windows.is_absolute(""));
        let unix = PathStyle::Unix;
        assert!(unix.is_absolute("/a"));
        assert!(!unix.is_absolute("a/b"));
        assert!(!unix.is_absolute("D:/a"));
    }

    #[test]
    fn root_prefixes_by_style() {
        let windows = PathStyle::Windows;
        assert_eq!(windows.root_prefix("D:/a/b"), "D:");
        assert_eq!(windows.root_prefix("D:"), "D:");
        assert_eq!(windows.root_prefix("//server/share/a/b"), "//server/share");
        assert_eq!(windows.root_prefix("//server/share"), "//server/share");
        assert_eq!(windows.root_prefix("a/b"), "");
        assert_eq!(PathStyle::Unix.root_prefix("/a/b"), "");
        assert_eq!(PathStyle::Unix.root_prefix("D:/a"), "");
    }

    #[test]
    fn shown_paths_separate_directories_with_slashes() {
        let path = Path::new("nested").join("deep").join("inner.lua");
        assert_eq!(shown(&path), "nested/deep/inner.lua");
        assert_eq!(shown_path(&path).to_string_lossy(), "nested/deep/inner.lua");
        assert_eq!(shown_path(&path), path);
    }

    #[cfg(unix)]
    #[test]
    fn a_backslash_in_a_unix_file_name_is_kept() {
        assert_eq!(shown(Path::new(r"lib/a\b.lua")), r"lib/a\b.lua");
        assert_eq!(
            shown_path(Path::new(r"lib/a\b.lua")),
            Path::new(r"lib/a\b.lua")
        );
    }

    #[cfg(windows)]
    #[test]
    fn a_backslash_in_a_windows_path_is_a_separator() {
        assert_eq!(shown(Path::new(r"lib\a\b.lua")), "lib/a/b.lua");
        assert_eq!(
            shown_path(Path::new(r"lib\a\b.lua")).to_string_lossy(),
            "lib/a/b.lua"
        );
    }
}
