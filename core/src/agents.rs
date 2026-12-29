//! Claude Code's own list of its chats, from `claude agents --json`: a JSON array with one object
//! per running chat, interactive or background, available without a terminal.

use std::path::PathBuf;

use codehud_shared::SessionId;
use serde::Deserialize;
use serde_json::Value;

use crate::{Error, Result};

/// What a listed chat is doing, as Claude Code reports it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
#[non_exhaustive]
pub enum AgentStatus {
    /// Waiting for the next prompt.
    Idle,
    /// Working on a turn.
    Busy,
    /// Waiting for the user in the terminal, such as at a permission prompt.
    Waiting,
    /// A status this build does not know.
    #[serde(other)]
    Unknown,
}

/// One chat as `claude agents --json` lists it.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentEntry {
    /// Claude Code's process.
    pub pid: u32,
    /// The folder the chat started in.
    pub cwd: PathBuf,
    /// Claude Code's id for the chat, as hooks report it.
    pub session_id: SessionId,
    /// The chat's name.
    #[serde(default)]
    pub name: Option<String>,
    /// What it is doing.
    pub status: AgentStatus,
    /// What a waiting chat waits for, such as `permission prompt`.
    #[serde(default)]
    pub waiting_for: Option<String>,
}

/// Reads the output of `claude agents --json`. An entry this build cannot read is skipped, so one
/// new kind of entry does not hide the others.
///
/// # Errors
/// Returns [`Error::Json`] when the output is not JSON, and [`Error::AgentsList`] when it is not
/// an array.
pub fn parse_agents(output: &[u8]) -> Result<Vec<AgentEntry>> {
    let Value::Array(entries) = serde_json::from_slice(output)? else {
        return Err(Error::AgentsList {
            reason: "the output is not a JSON array".to_owned(),
        });
    };
    Ok(entries
        .into_iter()
        .filter_map(|entry| AgentEntry::deserialize(entry).ok())
        .collect())
}

/// Reads the version from the output of `claude --version`, such as `2.1.345 (Claude Code)`.
///
/// # Errors
/// Returns [`Error::AgentsList`] when the output names no version.
pub fn parse_version(output: &[u8]) -> Result<String> {
    String::from_utf8_lossy(output)
        .split_whitespace()
        .next()
        .filter(|version| version.starts_with(|first: char| first.is_ascii_digit()))
        .map(str::to_owned)
        .ok_or_else(|| Error::AgentsList {
            reason: "`claude --version` names no version".to_owned(),
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    const LISTING: &str = r#"[
  {
    "pid": 17012,
    "cwd": "/Users/dev/api-server",
    "kind": "interactive",
    "startedAt": 1798315805593,
    "sessionId": "00000000-0000-4000-8000-000000000002",
    "name": "api-server",
    "status": "idle"
  },
  {
    "pid": 17077,
    "cwd": "/Users/dev/web-app",
    "kind": "background",
    "startedAt": 1798315805600,
    "sessionId": "00000000-0000-4000-8000-000000000004",
    "name": "web-app",
    "status": "waiting",
    "waitingFor": "permission prompt"
  },
  {
    "pid": "not a number",
    "sessionId": "00000000-0000-4000-8000-000000000006",
    "status": "busy"
  },
  {
    "pid": 17101,
    "cwd": "/Users/dev/docs",
    "sessionId": "00000000-0000-4000-8000-000000000008",
    "name": "docs",
    "status": "thinking"
  }
]"#;

    #[test]
    fn test_parse_agents_reads_entries_and_skips_unreadable_ones() {
        let entries = parse_agents(LISTING.as_bytes()).expect("parses");

        assert_eq!(entries.len(), 3);
        assert_eq!(entries[0].pid, 17012);
        assert_eq!(entries[0].cwd, PathBuf::from("/Users/dev/api-server"));
        assert_eq!(
            entries[0].session_id,
            SessionId::new("00000000-0000-4000-8000-000000000002")
        );
        assert_eq!(entries[0].name.as_deref(), Some("api-server"));
        assert_eq!(entries[0].status, AgentStatus::Idle);
        assert_eq!(entries[1].status, AgentStatus::Waiting);
        assert_eq!(entries[1].waiting_for.as_deref(), Some("permission prompt"));
        assert_eq!(entries[2].status, AgentStatus::Unknown);
    }

    #[test]
    fn test_parse_agents_empty_array_is_no_chats() {
        assert_eq!(parse_agents(b"[]").expect("parses"), Vec::new());
    }

    #[test]
    fn test_parse_agents_object_is_refused() {
        assert!(matches!(
            parse_agents(br#"{"sessions": []}"#),
            Err(Error::AgentsList { .. })
        ));
        assert!(matches!(parse_agents(b"oops"), Err(Error::Json(_))));
    }

    #[test]
    fn test_parse_version_reads_the_first_word() {
        assert_eq!(
            parse_version(b"2.1.345 (Claude Code)\n").expect("parses"),
            "2.1.345"
        );
        assert!(parse_version(b"error: unknown option").is_err());
        assert!(parse_version(b"").is_err());
    }
}
