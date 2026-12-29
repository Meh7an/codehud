//! The built-in list of programs that are never games, `core/data/not-games.toml`, built into the
//! binary: store clients and their helpers, Wine and Proton helpers, crash reporters, installers,
//! anti-cheat launchers, CodeHUD's own programs, and the tools Steam installs beside games
//! (AC-03, AC-04). CodeHUD never treats them as games, even inside a store's game folder. Editing
//! the file changes the list with no code change.

use std::path::Path;

use serde::Deserialize;

use crate::{Error, Result};

const BUILTIN: &str = include_str!("../../data/not-games.toml");
const SCHEMA: u32 = 1;
const EXE: &str = ".exe";

/// One program, or one group of programs, that is never a game.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NotGame {
    /// What it is, such as `Steam client`.
    pub name: String,
    /// Executable names, lowercase and without `.exe`, matched whole in any case, with or without
    /// `.exe` (INJ-21).
    #[serde(default)]
    pub files: Vec<String>,
    /// Steam app ids of tools Steam installs beside games, such as a Proton version.
    #[serde(default)]
    pub steam_apps: Vec<String>,
    /// Where the entry comes from.
    pub source: String,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct ListFile {
    schema: u32,
    #[serde(rename = "program")]
    programs: Vec<NotGame>,
}

/// The programs CodeHUD knows are never games.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NotGames {
    programs: Vec<NotGame>,
}

impl NotGames {
    /// The list built into this binary.
    ///
    /// # Errors
    /// Returns [`Error::NotGamesList`] if the built-in file is not valid, which its test rules
    /// out.
    pub fn builtin() -> Result<Self> {
        Self::parse(BUILTIN)
    }

    /// A list from TOML text in the built-in file's format.
    ///
    /// # Errors
    /// Returns [`Error::NotGamesList`] when the text is not valid TOML in that format, has another
    /// schema, or lists a program without a name, a source or anything to match, a file name that
    /// is not lowercase or ends in `.exe`, a Steam app id that is not a number, a program twice,
    /// or a file name or app id under two programs.
    pub fn parse(text: &str) -> Result<Self> {
        let file: ListFile = toml::from_str(text).map_err(|error| invalid(error.to_string()))?;
        if file.schema != SCHEMA {
            return Err(invalid(format!("schema {} is not {SCHEMA}", file.schema)));
        }
        check(&file.programs)?;
        Ok(Self {
            programs: file.programs,
        })
    }

    /// Every program.
    pub fn programs(&self) -> &[NotGame] {
        &self.programs
    }

    /// The program `executable` is, by its file name.
    pub fn program_for_file(&self, executable: &Path) -> Option<&NotGame> {
        let name = executable.file_name()?.to_string_lossy().to_lowercase();
        let name = name.strip_suffix(EXE).unwrap_or(&name);
        self.programs
            .iter()
            .find(|program| program.files.iter().any(|file| file == name))
    }

    /// The Steam tool with app id `id`.
    pub fn program_for_steam_app(&self, id: &str) -> Option<&NotGame> {
        self.programs
            .iter()
            .find(|program| program.steam_apps.iter().any(|app| app == id))
    }
}

fn invalid(reason: impl Into<String>) -> Error {
    Error::NotGamesList {
        reason: reason.into(),
    }
}

fn check(programs: &[NotGame]) -> Result<()> {
    for (index, program) in programs.iter().enumerate() {
        let name = program.name.trim();
        if name.is_empty() {
            return Err(invalid(format!("program {} has no name", index + 1)));
        }
        if program.source.trim().is_empty() {
            return Err(invalid(format!("{name} has no source")));
        }
        if program.files.is_empty() && program.steam_apps.is_empty() {
            return Err(invalid(format!("{name} has no file names or Steam apps")));
        }
        if let Some(file) = program
            .files
            .iter()
            .find(|file| file.is_empty() || **file != file.to_lowercase() || file.ends_with(EXE))
        {
            return Err(invalid(format!(
                "{name} has `{file}`, which is not a lowercase name without `.exe`"
            )));
        }
        if let Some(app) = program
            .steam_apps
            .iter()
            .find(|app| app.is_empty() || !app.bytes().all(|byte| byte.is_ascii_digit()))
        {
            return Err(invalid(format!(
                "{name} has Steam app `{app}`, which is not a number"
            )));
        }
        let earlier = &programs[..index];
        if earlier.iter().any(|other| other.name == program.name) {
            return Err(invalid(format!("{name} is listed twice")));
        }
        if let Some(file) = repeated(&program.files, |file| {
            earlier.iter().any(|other| other.files.contains(file))
        }) {
            return Err(invalid(format!("`{file}` is listed twice")));
        }
        if let Some(app) = repeated(&program.steam_apps, |app| {
            earlier.iter().any(|other| other.steam_apps.contains(app))
        }) {
            return Err(invalid(format!("Steam app `{app}` is listed twice")));
        }
    }
    Ok(())
}

/// The first of `values` already listed before it, or listed elsewhere as `elsewhere` says.
fn repeated(values: &[String], elsewhere: impl Fn(&String) -> bool) -> Option<&String> {
    values
        .iter()
        .enumerate()
        .find_map(|(at, value)| (values[..at].contains(value) || elsewhere(value)).then_some(value))
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::*;

    fn builtin() -> NotGames {
        NotGames::builtin().unwrap_or_else(|error| panic!("{error}"))
    }

    fn program_for(path: &str) -> Option<String> {
        builtin()
            .program_for_file(&PathBuf::from(path))
            .map(|program| program.name.clone())
    }

    #[test]
    fn test_builtin_list_is_valid_and_sourced() {
        let list = builtin();

        assert!(!list.programs().is_empty());
        assert!(
            list.programs()
                .iter()
                .all(|program| !program.source.trim().is_empty())
        );
    }

    #[test]
    fn test_builtin_list_matches_names_in_any_case_with_or_without_exe() {
        assert!(program_for("/Steam/steam").is_some());
        assert!(program_for("/Program Files (x86)/Steam/Steam.EXE").is_some());
        assert!(program_for("/opt/Steam/steamwebhelper").is_some());
        assert!(program_for("/Applications/CodeHUD.app/Contents/MacOS/codehud").is_some());
        assert_eq!(program_for("/Games/Hades/Hades.exe"), None);
        assert_eq!(program_for("/Games/steam-like/steamy.exe"), None);
    }

    #[test]
    fn test_builtin_list_names_steam_tools_by_app_id() {
        let list = builtin();
        let tools: Vec<&str> = list
            .programs()
            .iter()
            .flat_map(|program| program.steam_apps.iter().map(String::as_str))
            .collect();

        assert!(!tools.is_empty());
        assert!(
            tools
                .iter()
                .all(|id| list.program_for_steam_app(id).is_some())
        );
        assert!(list.program_for_steam_app("1145360").is_none());
    }

    #[test]
    fn test_parse_refuses_broken_lists() {
        let program = |name: &str, files: &str, apps: &str| {
            format!(
                "[[program]]\nname = \"{name}\"\nfiles = [{files}]\nsteam_apps = [{apps}]\n\
                 source = \"test\"\n"
            )
        };
        for text in [
            format!("schema = 2\n{}", program("One", "\"one\"", "")),
            format!("schema = 1\n{}", program("", "\"one\"", "")),
            format!("schema = 1\n{}", program("One", "", "")),
            format!("schema = 1\n{}", program("One", "\"One\"", "")),
            format!("schema = 1\n{}", program("One", "\"one.exe\"", "")),
            format!("schema = 1\n{}", program("One", "", "\"12a\"")),
            format!("schema = 1\n{}", program("One", "\"one\", \"one\"", "")),
            format!(
                "schema = 1\n{}{}",
                program("One", "\"one\"", ""),
                program("One", "\"two\"", "")
            ),
            format!(
                "schema = 1\n{}{}",
                program("One", "\"one\"", ""),
                program("Two", "\"one\"", "")
            ),
            format!(
                "schema = 1\n{}{}",
                program("One", "", "\"7\""),
                program("Two", "", "\"7\"")
            ),
            "schema = 1\n[[program]]\nname = \"One\"\nfiles = [\"one\"]\n".to_owned(),
        ] {
            assert!(
                matches!(NotGames::parse(&text), Err(Error::NotGamesList { .. })),
                "{text}"
            );
        }
    }
}
