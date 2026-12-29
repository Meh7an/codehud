//! How executable paths compare on each system, and which folder holds a game's own files.

use std::path::{Path, PathBuf};

/// Folders engines keep the executable in below the game's own folder (INJ-20: Unreal keeps it in
/// `Binaries\Win64`), compared in lowercase.
const BINARY_FOLDERS: [&str; 8] = [
    "binaries", "bin", "bin32", "bin64", "win32", "win64", "x64", "x86",
];

/// How a system compares executable paths. Windows and macOS file systems ignore letter case by
/// default, so there one game must stay one entry whatever case its path is written in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum PathRule {
    /// Byte for byte, as on Linux.
    Exact,
    /// Letter case ignored, as on macOS.
    FoldCase,
    /// Letter case ignored, `/` read as `\` and the `\\?\` prefix dropped, as on Windows.
    Windows,
}

impl PathRule {
    /// This system's rule.
    #[cfg(windows)]
    pub const NATIVE: Self = Self::Windows;
    /// This system's rule.
    #[cfg(target_os = "macos")]
    pub const NATIVE: Self = Self::FoldCase;
    /// This system's rule.
    #[cfg(not(any(windows, target_os = "macos")))]
    pub const NATIVE: Self = Self::Exact;

    /// `path` in the one form this rule gives every spelling of it.
    pub fn key(self, path: &Path) -> PathBuf {
        match self {
            Self::Exact => path.to_path_buf(),
            Self::FoldCase | Self::Windows => PathBuf::from(self.fold(path)),
        }
    }

    /// Whether `path` lies inside `folder`.
    pub fn contains(self, folder: &Path, path: &Path) -> bool {
        if folder.as_os_str().is_empty() {
            return false;
        }
        match self {
            Self::Exact => path != folder && path.starts_with(folder),
            Self::FoldCase | Self::Windows => {
                let separator = self.separator();
                let folder = self.fold(folder);
                let folder = folder.trim_end_matches(separator);
                self.fold(path)
                    .strip_prefix(folder)
                    .is_some_and(|rest| rest.len() > 1 && rest.starts_with(separator))
            }
        }
    }

    fn separator(self) -> char {
        match self {
            Self::Windows => '\\',
            Self::Exact | Self::FoldCase => '/',
        }
    }

    fn fold(self, path: &Path) -> String {
        let text = path.to_string_lossy();
        match self {
            Self::Windows => {
                let text = text.replace('/', "\\");
                let text = if let Some(share) = text.strip_prefix(r"\\?\UNC\") {
                    format!(r"\\{share}")
                } else if let Some(local) = text.strip_prefix(r"\\?\") {
                    local.to_owned()
                } else {
                    text
                };
                text.to_lowercase()
            }
            Self::Exact | Self::FoldCase => text.to_lowercase(),
        }
    }
}

/// The folder to search for a game's anti-cheat: the folder its store installed it in; else the
/// outermost macOS app bundle holding it; else the executable's folder, above the engine's binary
/// folders. `None` when that would be a file system root, which is never searched.
pub fn game_folder(executable: &Path, store_folder: Option<&Path>) -> Option<PathBuf> {
    if let Some(folder) = store_folder.or_else(|| outermost_bundle(executable)) {
        return Some(folder.to_path_buf());
    }
    let mut folder = executable.parent()?;
    while is_binary_folder(folder) {
        match folder.parent() {
            Some(parent) if parent.parent().is_some() => folder = parent,
            _ => break,
        }
    }
    folder.parent().map(|_| folder.to_path_buf())
}

/// The outermost macOS app bundle holding `executable`, such as `Hades.app`.
pub(super) fn outermost_bundle(executable: &Path) -> Option<&Path> {
    executable
        .ancestors()
        .skip(1)
        .filter(|folder| {
            folder
                .extension()
                .is_some_and(|extension| extension.eq_ignore_ascii_case("app"))
        })
        .last()
}

fn is_binary_folder(folder: &Path) -> bool {
    folder.file_name().is_some_and(|name| {
        let name = name.to_string_lossy().to_ascii_lowercase();
        BINARY_FOLDERS.contains(&name.as_str())
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn path(text: &str) -> PathBuf {
        PathBuf::from(text)
    }

    #[test]
    fn test_contains_under_the_case_insensitive_rules_ignores_case() {
        assert!(PathRule::FoldCase.contains(
            &path("/Users/dev/Library/Steam/steamapps/common/Hades/"),
            &path("/users/dev/library/steam/SteamApps/Common/hades/Game.macOS.app")
        ));
        assert!(PathRule::Windows.contains(
            &path(r"D:\SteamLibrary\steamapps\common\Rocket League"),
            &path(r"\\?\d:/steamlibrary/steamapps/common/rocket league/Binaries/Win64/RL.exe")
        ));
        assert!(
            !PathRule::Windows.contains(&path(r"D:\Games\Hex"), &path(r"D:\Games\Hexagon\hex.exe"))
        );
        assert!(!PathRule::FoldCase.contains(&path("/Games/Hex"), &path("/Games/Hex/")));
    }

    #[test]
    fn test_contains_under_the_exact_rule_compares_bytes() {
        let folder = path("/home/dev/.local/share/Steam/steamapps/common/Hex");

        assert!(PathRule::Exact.contains(&folder, &folder.join("hex.x86_64")));
        assert!(!PathRule::Exact.contains(
            &folder,
            &path("/home/dev/.local/share/Steam/steamapps/common/hex/hex.x86_64")
        ));
        assert!(!PathRule::Exact.contains(&folder, &folder));
        assert!(!PathRule::Exact.contains(&path(""), &folder));
    }

    #[test]
    fn test_game_folder_prefers_the_store_folder() {
        let store = path("/Steam/steamapps/common/Hades");
        let executable = store.join("Game.macOS.app/Contents/MacOS/Game.macOS");

        assert_eq!(game_folder(&executable, Some(&store)), Some(store));
    }

    #[test]
    fn test_game_folder_takes_the_outermost_app_bundle() {
        let bundle = path("/Applications/Moonlight.app");
        let executable = bundle.join("Contents/Helpers/Inner.app/Contents/MacOS/Inner");

        assert_eq!(game_folder(&executable, None), Some(bundle));
    }

    #[test]
    fn test_game_folder_climbs_above_engine_binary_folders() {
        let root = path("/Games/Rocket League");
        let executable = root.join("Binaries").join("Win64").join("RocketLeague.exe");
        let plain = path("/Games/Hex/hex");

        assert_eq!(game_folder(&executable, None), Some(root));
        assert_eq!(game_folder(&plain, None), Some(path("/Games/Hex")));
    }

    #[test]
    fn test_game_folder_never_gives_a_file_system_root() {
        let root = std::env::temp_dir()
            .ancestors()
            .last()
            .map(Path::to_path_buf)
            .expect("the temporary folder has a root");

        assert_eq!(game_folder(&root.join("game"), None), None);
        assert_eq!(
            game_folder(&root.join("bin").join("game"), None),
            Some(root.join("bin"))
        );
    }
}
