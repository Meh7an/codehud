//! Which store installed a game, and its id there, read from the stores' own files, which have
//! the same format on every system: Steam's `libraryfolders.vdf` and `appmanifest_<id>.acf`, and
//! the Epic Games Launcher's `.item` manifests. Each system's detector says where they are.

use std::{
    fs,
    iter::Peekable,
    path::{Path, PathBuf},
    str::Chars,
};

use codehud_shared::{Store, StoreRef};
use serde_json::Value as Json;

use super::paths::PathRule;

/// The file a Steam compatibility tool's folder holds, such as Proton's or a Steam Linux
/// Runtime's (Valve's compatibility tool interface).
const TOOL_MANIFEST: &str = "toolmanifest.vdf";

/// Where a system keeps the stores' files.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct StoreFolders {
    /// Steam's own folders, the ones holding `steamapps`; each one's
    /// `steamapps/libraryfolders.vdf` names Steam's other libraries.
    pub steam: Vec<PathBuf>,
    /// Folders holding the Epic Games Launcher's `.item` manifests.
    pub epic_manifests: Vec<PathBuf>,
}

/// One installed game a store lists.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoreEntry {
    /// The store and the game's id there.
    pub store: StoreRef,
    /// The name the store gives the game.
    pub name: String,
    /// The folder the store installed it in.
    pub folder: PathBuf,
}

/// Every installed game the stores' files list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoreIndex {
    rule: PathRule,
    entries: Vec<StoreEntry>,
    tools: Vec<PathBuf>,
    libraries: Vec<PathBuf>,
}

impl StoreIndex {
    /// Reads the stores' files in `folders`, comparing paths under `rule`. Files that cannot be
    /// read or are not in the store's format are skipped. A Steam app whose folder holds
    /// `toolmanifest.vdf` is a tool, such as Proton or a Steam Linux Runtime, not a game.
    pub fn load(folders: &StoreFolders, rule: PathRule) -> Self {
        let mut index = Self::new(Vec::new(), rule);
        for library in steam_libraries(&folders.steam, rule) {
            let apps = library.join("steamapps");
            for entry in steam_entries(&apps) {
                if entry.folder.join(TOOL_MANIFEST).is_file() {
                    index.tools.push(entry.folder);
                } else {
                    index.entries.push(entry);
                }
            }
            index.libraries.push(apps.join("common"));
        }
        for folder in &folders.epic_manifests {
            index.entries.extend(epic_entries(folder));
        }
        index
    }

    /// An index of `entries`, with no Steam tools or library folders.
    pub fn new(entries: Vec<StoreEntry>, rule: PathRule) -> Self {
        Self {
            rule,
            entries,
            tools: Vec::new(),
            libraries: Vec::new(),
        }
    }

    /// Every entry.
    pub fn entries(&self) -> &[StoreEntry] {
        &self.entries
    }

    /// The entry whose folder holds `executable`, the deepest one when folders nest.
    pub fn identify(&self, executable: &Path) -> Option<&StoreEntry> {
        self.entries
            .iter()
            .filter(|entry| self.rule.contains(&entry.folder, executable))
            .max_by_key(|entry| entry.folder.as_os_str().len())
    }

    /// The entry for `store`.
    pub fn get(&self, store: &StoreRef) -> Option<&StoreEntry> {
        self.entries.iter().find(|entry| entry.store == *store)
    }

    /// Whether `executable` belongs to a Steam tool, such as Proton.
    pub fn is_tool(&self, executable: &Path) -> bool {
        self.tools
            .iter()
            .any(|tool| self.rule.contains(tool, executable))
    }

    /// Whether `executable` lies in a Steam library's `steamapps/common` folder, as a game
    /// installed after the index was read does.
    pub fn in_library(&self, executable: &Path) -> bool {
        self.libraries
            .iter()
            .any(|library| self.rule.contains(library, executable))
    }
}

/// Steam's own folders and every library their `libraryfolders.vdf` names, once each.
fn steam_libraries(roots: &[PathBuf], rule: PathRule) -> Vec<PathBuf> {
    let mut libraries: Vec<PathBuf> = Vec::new();
    for root in roots {
        let named = fs::read_to_string(root.join("steamapps").join("libraryfolders.vdf"))
            .map(|text| library_folders(&text))
            .unwrap_or_default();
        for library in std::iter::once(root.clone()).chain(named) {
            if !libraries
                .iter()
                .any(|known| rule.key(known) == rule.key(&library))
            {
                libraries.push(library);
            }
        }
    }
    libraries
}

/// The game of every `appmanifest_<id>.acf` in a library's `steamapps` folder.
fn steam_entries(apps: &Path) -> Vec<StoreEntry> {
    read_files(apps, |name| {
        name.starts_with("appmanifest_") && name.ends_with(".acf")
    })
    .iter()
    .filter_map(|text| app_manifest(text, apps))
    .collect()
}

/// The game of every `.item` manifest in an Epic manifests folder.
fn epic_entries(folder: &Path) -> Vec<StoreEntry> {
    read_files(folder, |name| name.ends_with(".item"))
        .iter()
        .filter_map(|text| epic_item(text))
        .collect()
}

/// The text of every file in `folder` whose lowercase name `wanted` accepts.
fn read_files(folder: &Path, wanted: impl Fn(&str) -> bool) -> Vec<String> {
    let Ok(files) = fs::read_dir(folder) else {
        return Vec::new();
    };
    files
        .flatten()
        .filter(|file| wanted(&file.file_name().to_string_lossy().to_ascii_lowercase()))
        .filter_map(|file| fs::read_to_string(file.path()).ok())
        .collect()
}

/// The library paths in `libraryfolders.vdf`: each numbered block's `path`, or the numbered
/// value itself in the older format.
fn library_folders(text: &str) -> Vec<PathBuf> {
    let Some(root) = parse_key_values(text) else {
        return Vec::new();
    };
    let Some(KeyValue::Block(folders)) = root.get("libraryfolders") else {
        return Vec::new();
    };
    folders
        .iter()
        .filter(|(key, _)| !key.is_empty() && key.bytes().all(|byte| byte.is_ascii_digit()))
        .filter_map(|(_, value)| match value {
            KeyValue::Text(path) => Some(PathBuf::from(path)),
            KeyValue::Block(_) => value
                .get("path")
                .and_then(KeyValue::text)
                .map(PathBuf::from),
        })
        .collect()
}

/// The game an `appmanifest_<id>.acf` describes, installed under `apps/common`.
fn app_manifest(text: &str, apps: &Path) -> Option<StoreEntry> {
    let root = parse_key_values(text)?;
    let state = root.get("AppState")?;
    let id = state.get("appid")?.text()?;
    let folder = state.get("installdir")?.text()?;
    let name = state
        .get("name")
        .and_then(KeyValue::text)
        .filter(|name| !name.is_empty())
        .unwrap_or(folder);
    Some(StoreEntry {
        store: StoreRef {
            store: Store::Steam,
            id: id.to_owned(),
        },
        name: name.to_owned(),
        folder: apps.join("common").join(folder),
    })
}

/// The game an Epic `.item` manifest describes; `None` for an install that is not finished.
fn epic_item(text: &str) -> Option<StoreEntry> {
    let item: Json = serde_json::from_str(text).ok()?;
    let field = |key: &str| item.get(key).and_then(Json::as_str);
    if item.get("bIsIncompleteInstall").and_then(Json::as_bool) == Some(true) {
        return None;
    }
    let id = field("AppName")?;
    Some(StoreEntry {
        store: StoreRef {
            store: Store::Epic,
            id: id.to_owned(),
        },
        name: field("DisplayName").unwrap_or(id).to_owned(),
        folder: PathBuf::from(field("InstallLocation")?),
    })
}

/// A value in Valve's KeyValues text format: text, or a block of keys and values.
#[derive(Debug, Clone, PartialEq, Eq)]
enum KeyValue {
    Text(String),
    Block(Vec<(String, KeyValue)>),
}

impl KeyValue {
    /// The first value under `key` in a block, the key matched in any case.
    fn get(&self, key: &str) -> Option<&KeyValue> {
        match self {
            Self::Block(pairs) => pairs
                .iter()
                .find(|(name, _)| name.eq_ignore_ascii_case(key))
                .map(|(_, value)| value),
            Self::Text(_) => None,
        }
    }

    fn text(&self) -> Option<&str> {
        match self {
            Self::Text(text) => Some(text),
            Self::Block(_) => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum Token {
    Open,
    Close,
    Text(String),
}

/// Parses KeyValues text into the block of its top-level keys; `None` when braces do not match
/// or a key has no value.
fn parse_key_values(text: &str) -> Option<KeyValue> {
    parse_block(&mut tokenize(text).into_iter(), false)
}

fn parse_block(tokens: &mut impl Iterator<Item = Token>, nested: bool) -> Option<KeyValue> {
    let mut pairs = Vec::new();
    loop {
        let key = match tokens.next() {
            Some(Token::Text(key)) => key,
            Some(Token::Close) if nested => return Some(KeyValue::Block(pairs)),
            None if !nested => return Some(KeyValue::Block(pairs)),
            _ => return None,
        };
        let value = match tokens.next()? {
            Token::Text(value) => KeyValue::Text(value),
            Token::Open => parse_block(tokens, true)?,
            Token::Close => return None,
        };
        pairs.push((key, value));
    }
}

/// Quoted and bare strings, braces, with `//` comments and `[$PLATFORM]` conditions dropped.
fn tokenize(text: &str) -> Vec<Token> {
    let mut tokens = Vec::new();
    let mut chars = text.chars().peekable();
    while let Some(next) = chars.next() {
        match next {
            '{' => tokens.push(Token::Open),
            '}' => tokens.push(Token::Close),
            '"' => tokens.push(Token::Text(quoted(&mut chars))),
            '/' if chars.peek() == Some(&'/') => {
                chars
                    .by_ref()
                    .take_while(|next| *next != '\n')
                    .for_each(drop);
            }
            '[' => {
                chars
                    .by_ref()
                    .take_while(|next| *next != ']')
                    .for_each(drop);
            }
            next if next.is_whitespace() => {}
            next => {
                let mut bare = String::from(next);
                while let Some(&following) = chars.peek() {
                    if following.is_whitespace() || matches!(following, '{' | '}' | '"') {
                        break;
                    }
                    bare.push(following);
                    chars.next();
                }
                tokens.push(Token::Text(bare));
            }
        }
    }
    tokens
}

/// The rest of a quoted string, with Steam's escapes: `\\`, `\"`, `\n` and `\t`.
fn quoted(chars: &mut Peekable<Chars<'_>>) -> String {
    let mut text = String::new();
    while let Some(next) = chars.next() {
        match next {
            '"' => break,
            '\\' => match chars.next() {
                Some('n') => text.push('\n'),
                Some('t') => text.push('\t'),
                Some(escaped @ ('\\' | '"')) => text.push(escaped),
                Some(other) => {
                    text.push('\\');
                    text.push(other);
                }
                None => text.push('\\'),
            },
            other => text.push(other),
        }
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::TempDir;

    const LIBRARY_FOLDERS: &str = r#""libraryfolders"
{
	"0"
	{
		"path"		"C:\\Program Files (x86)\\Steam"
		"label"		""
		"apps"
		{
			"228980"		"0"
		}
	}
	"1"
	{
		"path"		"D:\\SteamLibrary"
	}
}
"#;

    const HADES_MANIFEST: &str = r#""AppState"
{
	"appid"		"1145360"
	"Universe"		"1"
	"name"		"Hades"
	"StateFlags"		"4"
	"installdir"		"Hades"
	"UserConfig"
	{
		"language"		"english"
	}
}
"#;

    fn steam(id: &str) -> StoreRef {
        StoreRef {
            store: Store::Steam,
            id: id.to_owned(),
        }
    }

    #[test]
    fn test_library_folders_reads_both_formats() {
        let old =
            "\"LibraryFolders\"\n{\n\t\"TimeNextStatsReport\"\t\"1\"\n\t\"1\"\t\"E:\\\\Games\"\n}";

        assert_eq!(
            library_folders(LIBRARY_FOLDERS),
            [
                PathBuf::from(r"C:\Program Files (x86)\Steam"),
                PathBuf::from(r"D:\SteamLibrary")
            ]
        );
        assert_eq!(library_folders(old), [PathBuf::from(r"E:\Games")]);
    }

    #[test]
    fn test_app_manifest_reads_id_name_and_folder() {
        let apps = PathBuf::from("/Steam/steamapps");

        let entry = app_manifest(HADES_MANIFEST, &apps).expect("reads");

        assert_eq!(entry.store, steam("1145360"));
        assert_eq!(entry.name, "Hades");
        assert_eq!(entry.folder, apps.join("common").join("Hades"));
    }

    #[test]
    fn test_parse_key_values_handles_escapes_comments_and_conditions() {
        let text = "// header\n\"Root\" { \"say\" \"a \\\"b\\\"\\tc\" [$WIN32] bare value }";

        let root = parse_key_values(text).expect("parses");
        let block = root.get("root").expect("has the root");

        assert_eq!(
            block.get("SAY").and_then(KeyValue::text),
            Some("a \"b\"\tc")
        );
        assert_eq!(block.get("bare").and_then(KeyValue::text), Some("value"));
    }

    #[test]
    fn test_parse_key_values_refuses_unbalanced_text() {
        for text in ["\"a\" {", "\"a\" { \"b\" }", "}", "\"a\" \"b\" }"] {
            assert_eq!(parse_key_values(text), None, "{text}");
        }
    }

    #[test]
    fn test_epic_item_reads_finished_installs_only() {
        let item = r#"{"AppName": "Sugar", "DisplayName": "Rocket League",
            "InstallLocation": "C:\\Program Files\\Epic Games\\rocketleague"}"#;
        let unfinished = r#"{"AppName": "Fn", "InstallLocation": "C:\\Fn",
            "bIsIncompleteInstall": true}"#;

        let entry = epic_item(item).expect("reads");

        assert_eq!(entry.store.store, Store::Epic);
        assert_eq!(entry.store.id, "Sugar");
        assert_eq!(entry.name, "Rocket League");
        assert_eq!(
            entry.folder,
            PathBuf::from(r"C:\Program Files\Epic Games\rocketleague")
        );
        assert_eq!(epic_item(unfinished), None);
        assert_eq!(epic_item("not json"), None);
    }

    #[test]
    fn test_store_index_loads_every_library_and_identifies_executables() {
        let dir = TempDir::new();
        let root = dir.path().join("Steam");
        let second = dir.path().join("Library Two");
        let epic = dir.path().join("Manifests");
        for folder in [
            root.join("steamapps"),
            second.join("steamapps"),
            epic.clone(),
        ] {
            fs::create_dir_all(&folder).expect("creates");
        }
        let folders_text = format!(
            "\"libraryfolders\" {{ \"0\" {{ \"path\" \"{}\" }} \"1\" {{ \"path\" \"{}\" }} }}",
            escape(&root),
            escape(&second)
        );
        fs::write(root.join("steamapps/libraryfolders.vdf"), folders_text).expect("writes");
        fs::write(
            second.join("steamapps").join("appmanifest_1145360.acf"),
            HADES_MANIFEST,
        )
        .expect("writes");
        let proton = root
            .join("steamapps")
            .join("common")
            .join("Proton - Experimental");
        fs::create_dir_all(&proton).expect("creates");
        fs::write(proton.join(TOOL_MANIFEST), "\"manifest\" {}").expect("writes");
        fs::write(
            root.join("steamapps").join("appmanifest_1493710.acf"),
            "\"AppState\" { \"appid\" \"1493710\" \"installdir\" \"Proton - Experimental\" }",
        )
        .expect("writes");
        let rocket = dir.path().join("Epic Games").join("rocketleague");
        fs::write(
            epic.join("A1.item"),
            format!(
                "{{\"AppName\": \"Sugar\", \"DisplayName\": \"Rocket League\", \
                 \"InstallLocation\": \"{}\"}}",
                escape(&rocket)
            ),
        )
        .expect("writes");
        let folders = StoreFolders {
            steam: vec![root.clone()],
            epic_manifests: vec![epic],
        };

        let index = StoreIndex::load(&folders, PathRule::NATIVE);

        let hades = second.join("steamapps").join("common").join("Hades");
        let rocket_game = rocket.join("Binaries").join("RocketLeague.exe");
        let new_game = root
            .join("steamapps")
            .join("common")
            .join("New")
            .join("new.exe");
        let id = |entry: &StoreEntry| entry.store.id.clone();
        assert_eq!(index.entries().len(), 2);
        assert_eq!(
            index.identify(&hades.join("Hades.exe")).map(id),
            Some("1145360".to_owned())
        );
        assert_eq!(
            index.identify(&rocket_game).map(id),
            Some("Sugar".to_owned())
        );
        assert_eq!(
            index
                .get(&steam("1145360"))
                .map(|entry| entry.folder.clone()),
            Some(hades.clone())
        );
        assert!(index.in_library(&new_game));
        assert!(!index.in_library(&dir.path().join("Elsewhere").join("game.exe")));
        let wine = proton.join("files").join("bin").join("wineserver");
        assert!(index.is_tool(&wine));
        assert_eq!(index.identify(&wine), None);
        assert!(!index.is_tool(&hades.join("Hades.exe")));
    }

    #[test]
    fn test_store_index_identifies_the_deepest_folder() {
        let index = StoreIndex::new(
            vec![
                StoreEntry {
                    store: steam("1"),
                    name: "Outer".to_owned(),
                    folder: PathBuf::from("/Games/Outer"),
                },
                StoreEntry {
                    store: steam("2"),
                    name: "Inner".to_owned(),
                    folder: PathBuf::from("/Games/Outer/Inner"),
                },
            ],
            PathRule::Exact,
        );

        let inner = index.identify(Path::new("/Games/Outer/Inner/inner"));
        let outer = index.identify(Path::new("/Games/Outer/outer"));

        assert_eq!(inner.map(|entry| entry.store.id.as_str()), Some("2"));
        assert_eq!(outer.map(|entry| entry.store.id.as_str()), Some("1"));
        assert_eq!(index.identify(Path::new("/Games/Other/other")), None);
    }

    fn escape(path: &Path) -> String {
        path.to_string_lossy().replace('\\', "\\\\")
    }
}
