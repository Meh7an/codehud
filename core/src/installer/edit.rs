//! The text edits that add CodeHUD's hook handlers to Claude Code's settings and take them out
//! again. Only CodeHUD's own handlers change; every other byte stays where it was, and new
//! entries go first in their object or array, in the indentation the file already uses.

use std::ops::Range;

use serde::{Serialize, Serializer, de::IgnoredAny, ser::SerializeMap};
use serde_json::{Value, json, ser::PrettyFormatter};

use super::{
    HOOK_EVENTS, Malformed,
    json::{Node, parse},
    timeout_for,
};

/// The file name of the hook binary; any handler whose command runs it belongs to CodeHUD,
/// wherever it lives.
const HOOK_FILE_NAME: &str = "codehud-hook";
const HOOK_FILE_NAME_EXE: &str = "codehud-hook.exe";
const DEFAULT_INDENT: &str = "  ";

/// How a settings file stands with CodeHUD.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Connection {
    /// No CodeHUD handler anywhere.
    Absent,
    /// Exactly CodeHUD's current handler on every event it registers, and nowhere else.
    Current,
    /// Some CodeHUD handler is missing, different, repeated or on an event it no longer uses.
    Outdated,
}

/// Settings text accepted for editing: valid JSON whose hooks are laid out as Claude Code reads
/// them.
#[derive(Debug)]
pub(super) struct Settings<'a> {
    text: &'a str,
    root: Node,
}

impl<'a> Settings<'a> {
    /// Checks `text` and reads where everything sits.
    ///
    /// # Errors
    /// Returns [`Malformed`] when it is not valid JSON, or when the top level, `hooks`, an event
    /// CodeHUD registers or one of its groups has another shape.
    pub(super) fn read(text: &'a str) -> Result<Self, Malformed> {
        if let Err(error) = serde_json::from_str::<IgnoredAny>(text) {
            return Err(Malformed::InvalidJson {
                line: error.line(),
                column: error.column(),
            });
        }
        let root = parse(text).ok_or(Malformed::InvalidJson { line: 1, column: 1 })?;
        let settings = Self { text, root };
        settings.check_shape()?;
        Ok(settings)
    }

    /// Whether this file sets `disableAllHooks` to true.
    pub(super) fn disables_all_hooks(&self) -> bool {
        self.root
            .member("disableAllHooks")
            .is_some_and(|member| &self.text[member.value.span.clone()] == "true")
    }

    /// How the file stands with CodeHUD's handler running `hook`.
    pub(super) fn connection(&self, hook: &str) -> Connection {
        let Some(hooks) = self.hooks() else {
            return Connection::Absent;
        };
        let mut found = false;
        let mut current = true;
        for event in hooks.members().unwrap_or_default() {
            if codehud_handlers(&event.value).next().is_some() {
                found = true;
                current &= HOOK_EVENTS.contains(&event.key.as_str());
            }
        }
        if !found {
            return Connection::Absent;
        }
        current &= HOOK_EVENTS
            .iter()
            .all(|name| self.event_is_current(hooks, name, hook));
        if current {
            Connection::Current
        } else {
            Connection::Outdated
        }
    }

    /// The text without any CodeHUD handler, or `None` when it has none. A group, event or
    /// `hooks` object left empty by the removal goes too, as CodeHUD added it.
    pub(super) fn without_codehud(&self) -> Option<String> {
        let edits = self.removals();
        (!edits.is_empty()).then(|| apply(self.text, edits))
    }

    /// The text with CodeHUD's handler first on every event it registers. Call it on text with
    /// no CodeHUD handler left, or handlers end up repeated.
    ///
    /// # Errors
    /// Returns [`serde_json::Error`] when an entry cannot be written, which a valid hook path
    /// never causes.
    pub(super) fn with_codehud(&self, hook: &str) -> Result<String, serde_json::Error> {
        let layout = Layout::of(self.text, &self.root);
        let mut edits = Vec::new();
        match self.hooks() {
            None => edits.push(layout.insert(&self.root, &[Piece::Hooks], hook)?),
            Some(hooks) => {
                let missing: Vec<Piece<'_>> = HOOK_EVENTS
                    .iter()
                    .filter(|name| hooks.member(name).is_none())
                    .map(|name| Piece::Event(name))
                    .collect();
                if !missing.is_empty() {
                    edits.push(layout.insert(hooks, &missing, hook)?);
                }
                for name in HOOK_EVENTS {
                    if let Some(event) = hooks.member(name) {
                        edits.push(layout.insert(&event.value, &[Piece::Group(name)], hook)?);
                    }
                }
            }
        }
        Ok(apply(self.text, edits))
    }

    fn check_shape(&self) -> Result<(), Malformed> {
        if self.root.members().is_none() {
            return Err(shape(String::new()));
        }
        let hooks = match self.root.member("hooks") {
            None => return Ok(()),
            Some(member) if member.value.members().is_some() => &member.value,
            Some(_) => return Err(shape("hooks".to_owned())),
        };
        for name in HOOK_EVENTS {
            let Some(event) = hooks.member(name) else {
                continue;
            };
            let groups = event
                .value
                .items()
                .ok_or_else(|| shape(format!("hooks.{name}")))?;
            for (index, group) in groups.iter().enumerate() {
                group
                    .member("hooks")
                    .and_then(|member| member.value.items())
                    .ok_or_else(|| shape(format!("hooks.{name}[{index}]")))?;
            }
        }
        Ok(())
    }

    fn hooks(&self) -> Option<&Node> {
        self.root
            .member("hooks")
            .map(|member| &member.value)
            .filter(|value| value.members().is_some())
    }

    fn event_is_current(&self, hooks: &Node, name: &str, hook: &str) -> bool {
        let Some(groups) = hooks.member(name).and_then(|event| event.value.items()) else {
            return false;
        };
        let ours: Vec<&Node> = groups
            .iter()
            .filter(|group| handlers(group).iter().any(is_codehud))
            .collect();
        let [group] = ours.as_slice() else {
            return false;
        };
        serde_json::from_str::<Value>(&self.text[group.span.clone()])
            .is_ok_and(|value| value == expected_group(hook, timeout_for(name)))
    }

    fn removals(&self) -> Vec<Edit> {
        let Some(hooks) = self.hooks() else {
            return Vec::new();
        };
        let events = hooks.members().unwrap_or_default();
        let mut edits = Vec::new();
        let mut emptied = Vec::new();
        for (event_index, event) in events.iter().enumerate() {
            let Some(groups) = event.value.items() else {
                continue;
            };
            let mut whole = Vec::new();
            for (group_index, group) in groups.iter().enumerate() {
                let Some(list) = group.member("hooks").map(|member| &member.value) else {
                    continue;
                };
                let items = list.items().unwrap_or_default();
                let ours = positions(items, is_codehud);
                if ours.is_empty() {
                    continue;
                }
                if ours.len() == items.len() {
                    whole.push(group_index);
                } else {
                    edits.extend(removal(list, &spans(items), &ours));
                }
            }
            if whole.is_empty() {
                continue;
            }
            if whole.len() == groups.len() {
                emptied.push(event_index);
            } else {
                edits.extend(removal(&event.value, &spans(groups), &whole));
            }
        }
        if emptied.is_empty() {
            return edits;
        }
        if emptied.len() < events.len() {
            let member_spans: Vec<Range<usize>> =
                events.iter().map(|member| member.span.clone()).collect();
            edits.extend(removal(hooks, &member_spans, &emptied));
            return edits;
        }
        let members = self.root.members().unwrap_or_default();
        let Some(hooks_index) = members.iter().rposition(|member| member.key == "hooks") else {
            return edits;
        };
        if members.len() == 1 {
            return vec![Edit {
                range: self.root.span.clone(),
                text: "{}".to_owned(),
            }];
        }
        let member_spans: Vec<Range<usize>> =
            members.iter().map(|member| member.span.clone()).collect();
        removal(&self.root, &member_spans, &[hooks_index])
    }
}

/// The text of a settings file that holds only CodeHUD's handlers.
///
/// # Errors
/// Returns [`serde_json::Error`] when an entry cannot be written, which a valid hook path never
/// causes.
pub(super) fn fresh(hook: &str) -> Result<String, serde_json::Error> {
    let body = to_text(
        &Root {
            hooks: Events {
                hook,
                names: &HOOK_EVENTS,
            },
        },
        DEFAULT_INDENT,
        false,
    )?;
    Ok(format!("{body}\n"))
}

/// Whether `command` runs CodeHUD's hook binary, quoted or not, from any folder.
pub(super) fn is_codehud_command(command: &str) -> bool {
    let name = command
        .trim()
        .trim_matches(['"', '\''])
        .rsplit(['/', '\\'])
        .next()
        .unwrap_or_default();
    name == HOOK_FILE_NAME || name.eq_ignore_ascii_case(HOOK_FILE_NAME_EXE)
}

fn shape(key: String) -> Malformed {
    Malformed::UnexpectedShape { key }
}

fn is_codehud(handler: &Node) -> bool {
    handler
        .member("command")
        .and_then(|member| member.value.as_str())
        .is_some_and(is_codehud_command)
}

fn handlers(group: &Node) -> &[Node] {
    group
        .member("hooks")
        .and_then(|member| member.value.items())
        .unwrap_or_default()
}

fn codehud_handlers(event: &Node) -> impl Iterator<Item = &Node> {
    event
        .items()
        .unwrap_or_default()
        .iter()
        .flat_map(|group| handlers(group).iter())
        .filter(|handler| is_codehud(handler))
}

fn positions(items: &[Node], keep: fn(&Node) -> bool) -> Vec<usize> {
    items
        .iter()
        .enumerate()
        .filter(|(_, item)| keep(item))
        .map(|(index, _)| index)
        .collect()
}

fn spans(items: &[Node]) -> Vec<Range<usize>> {
    items.iter().map(|item| item.span.clone()).collect()
}

fn expected_group(hook: &str, timeout: u32) -> Value {
    json!({ "hooks": [{ "type": "command", "command": hook, "args": [], "timeout": timeout }] })
}

/// One replacement in the text: `range` becomes `text`.
#[derive(Debug)]
struct Edit {
    range: Range<usize>,
    text: String,
}

/// The edits that remove the children at `remove` (indices into `children`, ascending) from
/// `container`, each run of neighbours with the separator before or after it, so a child added
/// first comes out leaving the text as it was before.
fn removal(container: &Node, children: &[Range<usize>], remove: &[usize]) -> Vec<Edit> {
    let mut edits = Vec::new();
    let mut index = 0;
    while index < remove.len() {
        let first = remove[index];
        let mut last = first;
        while index + 1 < remove.len() && remove[index + 1] == last + 1 {
            index += 1;
            last += 1;
        }
        index += 1;
        let range = if last + 1 < children.len() {
            children[first].start..children[last + 1].start
        } else if first > 0 {
            children[first - 1].end..children[last].end
        } else {
            container.span.start + 1..container.span.end - 1
        };
        edits.push(Edit {
            range,
            text: String::new(),
        });
    }
    edits
}

fn apply(text: &str, mut edits: Vec<Edit>) -> String {
    edits.sort_by_key(|edit| edit.range.start);
    let mut out = String::with_capacity(text.len());
    let mut at = 0;
    for edit in edits {
        let start = edit.range.start.max(at);
        out.push_str(&text[at..start]);
        out.push_str(&edit.text);
        at = edit.range.end.max(start);
    }
    out.push_str(&text[at..]);
    out
}

/// What the installer adds to a container.
#[derive(Debug, Clone, Copy)]
enum Piece<'a> {
    /// The `hooks` object with every event.
    Hooks,
    /// One event with CodeHUD's group in it.
    Event(&'a str),
    /// CodeHUD's group for one event.
    Group(&'a str),
}

/// How the file is written: its indent step, line ending and whether it spreads over lines.
#[derive(Debug)]
struct Layout<'a> {
    text: &'a str,
    unit: String,
    newline: &'static str,
    multiline: bool,
}

impl<'a> Layout<'a> {
    fn of(text: &'a str, root: &Node) -> Self {
        let unit = root
            .members()
            .and_then(<[_]>::first)
            .and_then(|member| line_indent(text, member.span.start))
            .filter(|indent| !indent.is_empty())
            .unwrap_or(DEFAULT_INDENT)
            .to_owned();
        let multiline =
            text.trim_end().contains('\n') || root.members().is_some_and(<[_]>::is_empty);
        Self {
            text,
            unit,
            newline: if text.contains("\r\n") { "\r\n" } else { "\n" },
            multiline,
        }
    }

    /// Puts `pieces` first in `container`, in the indentation its children already have, or
    /// replaces an empty container with one holding them.
    fn insert(
        &self,
        container: &Node,
        pieces: &[Piece<'_>],
        hook: &str,
    ) -> Result<Edit, serde_json::Error> {
        let open = container.span.start;
        let first_child = container
            .members()
            .and_then(|members| members.first().map(|member| member.span.start))
            .or_else(|| {
                container
                    .items()
                    .and_then(|items| items.first())
                    .map(|item| item.span.start)
            });
        let Some(first_child) = first_child else {
            return self.fill(container, pieces, hook);
        };
        let text = match line_indent(self.text, first_child) {
            Some(indent) => {
                let mut text = String::new();
                for piece in pieces {
                    text.push_str(self.newline);
                    text.push_str(indent);
                    text.push_str(&self.render(*piece, hook, indent, false)?);
                    text.push(',');
                }
                text
            }
            None => {
                let mut text = String::new();
                for piece in pieces {
                    text.push_str(&self.render(*piece, hook, "", true)?);
                    text.push(',');
                }
                text
            }
        };
        Ok(Edit {
            range: open + 1..open + 1,
            text,
        })
    }

    fn fill(
        &self,
        container: &Node,
        pieces: &[Piece<'_>],
        hook: &str,
    ) -> Result<Edit, serde_json::Error> {
        let (open, close) = if container.items().is_some() {
            ('[', ']')
        } else {
            ('{', '}')
        };
        let text = if self.multiline {
            let base = leading_indent(self.text, container.span.start);
            let child = format!("{base}{}", self.unit);
            let separator = format!(",{}{child}", self.newline);
            let body = pieces
                .iter()
                .map(|piece| self.render(*piece, hook, &child, false))
                .collect::<Result<Vec<_>, _>>()?
                .join(&separator);
            format!(
                "{open}{nl}{child}{body}{nl}{base}{close}",
                nl = self.newline
            )
        } else {
            let body = pieces
                .iter()
                .map(|piece| self.render(*piece, hook, "", true))
                .collect::<Result<Vec<_>, _>>()?
                .join(",");
            format!("{open}{body}{close}")
        };
        Ok(Edit {
            range: container.span.clone(),
            text,
        })
    }

    fn render(
        &self,
        piece: Piece<'_>,
        hook: &str,
        indent: &str,
        compact: bool,
    ) -> Result<String, serde_json::Error> {
        let (key, body) = match piece {
            Piece::Hooks => {
                let events = Events {
                    hook,
                    names: &HOOK_EVENTS,
                };
                (Some("hooks"), to_text(&events, &self.unit, compact)?)
            }
            Piece::Event(name) => {
                let groups = [Group::new(hook, name)];
                (Some(name), to_text(&groups, &self.unit, compact)?)
            }
            Piece::Group(name) => (None, to_text(&Group::new(hook, name), &self.unit, compact)?),
        };
        let body = body.replace('\n', &format!("{}{indent}", self.newline));
        Ok(match key {
            Some(key) => {
                let separator = if compact { ":" } else { ": " };
                format!("{}{separator}{body}", serde_json::to_string(key)?)
            }
            None => body,
        })
    }
}

/// The indentation before `position` when it starts a line, else `None`.
fn line_indent(text: &str, position: usize) -> Option<&str> {
    let start = text[..position].rfind('\n').map_or(0, |index| index + 1);
    let indent = &text[start..position];
    indent
        .bytes()
        .all(|byte| byte == b' ' || byte == b'\t')
        .then_some(indent)
}

/// The indentation of the line holding `position`.
fn leading_indent(text: &str, position: usize) -> &str {
    let start = text[..position].rfind('\n').map_or(0, |index| index + 1);
    let line = &text[start..position];
    let end = line
        .bytes()
        .position(|byte| byte != b' ' && byte != b'\t')
        .unwrap_or(line.len());
    &line[..end]
}

fn to_text<T: Serialize + ?Sized>(
    value: &T,
    unit: &str,
    compact: bool,
) -> Result<String, serde_json::Error> {
    if compact {
        return serde_json::to_string(value);
    }
    let mut out = Vec::new();
    let mut serializer = serde_json::Serializer::with_formatter(
        &mut out,
        PrettyFormatter::with_indent(unit.as_bytes()),
    );
    value.serialize(&mut serializer)?;
    Ok(String::from_utf8_lossy(&out).into_owned())
}

#[derive(Debug, Serialize)]
struct Root<'a> {
    hooks: Events<'a>,
}

/// CodeHUD's events in the order it writes them, each with its one group.
#[derive(Debug)]
struct Events<'a> {
    hook: &'a str,
    names: &'a [&'a str],
}

impl Serialize for Events<'_> {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let mut map = serializer.serialize_map(Some(self.names.len()))?;
        for name in self.names {
            map.serialize_entry(name, &[Group::new(self.hook, name)])?;
        }
        map.end()
    }
}

#[derive(Debug, Serialize)]
struct Group<'a> {
    hooks: [Handler<'a>; 1],
}

impl<'a> Group<'a> {
    fn new(hook: &'a str, event: &str) -> Self {
        Self {
            hooks: [Handler {
                kind: "command",
                command: hook,
                args: [],
                timeout: timeout_for(event),
            }],
        }
    }
}

/// One command handler in exec form: `args` present, so Claude Code starts the binary with no
/// shell and a path with spaces needs no quoting.
#[derive(Debug, Serialize)]
struct Handler<'a> {
    #[serde(rename = "type")]
    kind: &'static str,
    command: &'a str,
    args: [&'static str; 0],
    timeout: u32,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn shape_of(text: &str) -> Option<String> {
        match Settings::read(text) {
            Err(Malformed::UnexpectedShape { key }) => Some(key),
            _ => None,
        }
    }

    #[test]
    fn test_is_codehud_command_matches_the_binary_wherever_it_lives() {
        assert!(is_codehud_command(
            "/Applications/CodeHUD.app/Contents/MacOS/codehud-hook"
        ));
        assert!(is_codehud_command("\"/Users/dev/My Apps/codehud-hook\""));
        assert!(is_codehud_command(
            r"C:\Program Files\CodeHUD\CODEHUD-HOOK.EXE"
        ));
        assert!(is_codehud_command("codehud-hook"));
        assert!(!is_codehud_command("/usr/local/bin/codehud-hook-old"));
        assert!(!is_codehud_command("/usr/local/bin/codehud"));
        assert!(!is_codehud_command("rtk hook claude"));
    }

    #[test]
    fn test_read_names_the_part_with_the_wrong_shape() {
        assert_eq!(shape_of("[]"), Some(String::new()));
        assert_eq!(shape_of(r#"{"hooks": []}"#), Some("hooks".to_owned()));
        assert_eq!(
            shape_of(r#"{"hooks": {"Stop": [{"command": "x"}]}}"#),
            Some("hooks.Stop[0]".to_owned())
        );
        assert_eq!(
            shape_of(r#"{"hooks": {"PreToolUse": {"odd": true}}}"#),
            None
        );
    }

    #[test]
    fn test_disables_all_hooks_reads_only_a_true_value() {
        let read = |text| Settings::read(text).expect("valid").disables_all_hooks();

        assert!(read(r#"{"disableAllHooks": true}"#));
        assert!(!read(r#"{"disableAllHooks": false}"#));
        assert!(!read(r#"{"disableAllHooks": "true"}"#));
        assert!(!read("{}"));
    }
}
