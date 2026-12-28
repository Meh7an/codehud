use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::{
    fields::{Fields, put_optional},
    string_enum::string_enum,
};

string_enum! {
    /// Where Claude Code stores a permission change.
    pub enum PermissionDestination {
        /// Only this chat, until it ends.
        Session => "session",
        /// The project's `.claude/settings.local.json`.
        LocalSettings => "localSettings",
        /// The project's `.claude/settings.json`.
        ProjectSettings => "projectSettings",
        /// The user's own settings.
        UserSettings => "userSettings",
    }
}

string_enum! {
    /// What a permission rule does to matching tool uses.
    pub enum RuleBehavior {
        /// Run without asking.
        Allow => "allow",
        /// Refuse without asking.
        Deny => "deny",
        /// Always ask.
        Ask => "ask",
    }
}

/// One permission rule: a tool, and optionally what it is used on (`domain:example.com`).
///
/// Fields this version does not know are kept in `extra`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(try_from = "Map<String, Value>", into = "Map<String, Value>")]
pub struct PermissionRule {
    /// The tool's name, such as `WebFetch` or `Bash`.
    pub tool_name: String,
    /// What the rule matches within the tool, such as `domain:example.com`.
    pub rule_content: Option<String>,
    /// Every other field, as sent.
    pub extra: Map<String, Value>,
}

impl TryFrom<Map<String, Value>> for PermissionRule {
    type Error = serde_json::Error;

    fn try_from(map: Map<String, Value>) -> Result<Self, Self::Error> {
        let mut fields = Fields::new(map);
        Ok(Self {
            tool_name: fields.required("toolName")?,
            rule_content: fields.optional("ruleContent")?,
            extra: fields.into_extra(),
        })
    }
}

impl From<PermissionRule> for Map<String, Value> {
    fn from(rule: PermissionRule) -> Self {
        let mut map = rule.extra;
        map.insert("toolName".to_owned(), Value::String(rule.tool_name));
        put_optional(&mut map, "ruleContent", rule.rule_content);
        map
    }
}

/// Rules to add, replace or remove, and what they do.
#[derive(Debug, Clone, PartialEq)]
pub struct RuleSet {
    /// The rules.
    pub rules: Vec<PermissionRule>,
    /// What the rules do.
    pub behavior: Option<RuleBehavior>,
}

/// What a permission update changes.
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub enum PermissionChange {
    /// Adds rules (`addRules`).
    AddRules(RuleSet),
    /// Replaces rules (`replaceRules`).
    ReplaceRules(RuleSet),
    /// Removes rules (`removeRules`).
    RemoveRules(RuleSet),
    /// Switches the permission mode, such as `acceptEdits` (`setMode`).
    SetMode(String),
    /// Lets Claude work in more folders (`addDirectories`).
    AddDirectories(Vec<String>),
    /// Takes folders away (`removeDirectories`).
    RemoveDirectories(Vec<String>),
    /// An update type this version does not know; its fields stay in `extra`.
    Unknown(String),
}

/// One permission change, as Claude Code suggests it in `permission_suggestions` and accepts it
/// back in `updatedPermissions`. "Always" means whatever these say, so they are kept whole:
/// fields this version does not know stay in `extra`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(try_from = "Map<String, Value>", into = "Map<String, Value>")]
pub struct PermissionUpdate {
    /// What changes.
    pub change: PermissionChange,
    /// Where the change is stored.
    pub destination: Option<PermissionDestination>,
    /// Every other field, as sent.
    pub extra: Map<String, Value>,
}

fn take_rule_set(fields: &mut Fields) -> Result<RuleSet, serde_json::Error> {
    Ok(RuleSet {
        rules: fields.required("rules")?,
        behavior: fields.optional("behavior")?,
    })
}

fn put_rule_set(map: &mut Map<String, Value>, kind: &str, set: RuleSet) {
    map.insert("type".to_owned(), Value::String(kind.to_owned()));
    let rules = set
        .rules
        .into_iter()
        .map(|rule| Value::Object(rule.into()))
        .collect();
    map.insert("rules".to_owned(), Value::Array(rules));
    put_optional(map, "behavior", set.behavior);
}

fn put_directories(map: &mut Map<String, Value>, kind: &str, directories: Vec<String>) {
    map.insert("type".to_owned(), Value::String(kind.to_owned()));
    let directories = directories.into_iter().map(Value::String).collect();
    map.insert("directories".to_owned(), Value::Array(directories));
}

impl TryFrom<Map<String, Value>> for PermissionUpdate {
    type Error = serde_json::Error;

    fn try_from(map: Map<String, Value>) -> Result<Self, Self::Error> {
        let mut fields = Fields::new(map);
        let kind: String = fields.required("type")?;
        let change = match kind.as_str() {
            "addRules" => PermissionChange::AddRules(take_rule_set(&mut fields)?),
            "replaceRules" => PermissionChange::ReplaceRules(take_rule_set(&mut fields)?),
            "removeRules" => PermissionChange::RemoveRules(take_rule_set(&mut fields)?),
            "setMode" => PermissionChange::SetMode(fields.required("mode")?),
            "addDirectories" => PermissionChange::AddDirectories(fields.required("directories")?),
            "removeDirectories" => {
                PermissionChange::RemoveDirectories(fields.required("directories")?)
            }
            _ => PermissionChange::Unknown(kind),
        };
        Ok(Self {
            change,
            destination: fields.optional("destination")?,
            extra: fields.into_extra(),
        })
    }
}

impl From<PermissionUpdate> for Map<String, Value> {
    fn from(update: PermissionUpdate) -> Self {
        let mut map = update.extra;
        match update.change {
            PermissionChange::AddRules(set) => put_rule_set(&mut map, "addRules", set),
            PermissionChange::ReplaceRules(set) => put_rule_set(&mut map, "replaceRules", set),
            PermissionChange::RemoveRules(set) => put_rule_set(&mut map, "removeRules", set),
            PermissionChange::SetMode(mode) => {
                map.insert("type".to_owned(), Value::String("setMode".to_owned()));
                map.insert("mode".to_owned(), Value::String(mode));
            }
            PermissionChange::AddDirectories(directories) => {
                put_directories(&mut map, "addDirectories", directories);
            }
            PermissionChange::RemoveDirectories(directories) => {
                put_directories(&mut map, "removeDirectories", directories);
            }
            PermissionChange::Unknown(kind) => {
                map.insert("type".to_owned(), Value::String(kind));
            }
        }
        put_optional(&mut map, "destination", update.destination);
        map
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn parse(value: Value) -> PermissionUpdate {
        serde_json::from_value(value).expect("update parses")
    }

    #[test]
    fn test_permission_update_add_rules_reads_rule_and_destination() {
        let update = parse(json!({
            "type": "addRules",
            "rules": [{"toolName": "WebFetch", "ruleContent": "domain:example.com"}],
            "behavior": "allow",
            "destination": "localSettings"
        }));

        let PermissionChange::AddRules(set) = &update.change else {
            panic!("expected addRules, got {:?}", update.change);
        };
        assert_eq!(set.rules[0].tool_name, "WebFetch");
        assert_eq!(
            set.rules[0].rule_content.as_deref(),
            Some("domain:example.com")
        );
        assert_eq!(set.behavior, Some(RuleBehavior::Allow));
        assert_eq!(
            update.destination,
            Some(PermissionDestination::LocalSettings)
        );
    }

    #[test]
    fn test_permission_update_every_kind_round_trips_unchanged() {
        let updates = [
            json!({"type": "addRules", "rules": [{"toolName": "Bash"}], "behavior": "deny",
                   "destination": "projectSettings"}),
            json!({"type": "replaceRules", "rules": [], "destination": "userSettings"}),
            json!({"type": "removeRules", "rules": [{"toolName": "Read", "ruleContent": "x",
                   "future": 1}], "behavior": "ask", "destination": "session"}),
            json!({"type": "setMode", "mode": "acceptEdits", "destination": "session"}),
            json!({"type": "addDirectories", "directories": ["/Users/dev/scratch"],
                   "destination": "session"}),
            json!({"type": "removeDirectories", "directories": ["/tmp"]}),
        ];

        for value in updates {
            let back = serde_json::to_value(parse(value.clone())).expect("serializes");
            assert_eq!(back, value);
        }
    }

    #[test]
    fn test_permission_update_unknown_kind_keeps_every_field() {
        let value = json!({"type": "grantEverything", "scope": {"all": true},
                           "destination": "cloudSettings"});

        let update = parse(value.clone());

        assert_eq!(
            update.change,
            PermissionChange::Unknown("grantEverything".to_owned())
        );
        assert_eq!(
            update.destination,
            Some(PermissionDestination::Unknown("cloudSettings".to_owned()))
        );
        assert_eq!(serde_json::to_value(update).expect("serializes"), value);
    }

    #[test]
    fn test_permission_update_without_type_is_an_error() {
        let result = serde_json::from_value::<PermissionUpdate>(json!({"mode": "plan"}));

        assert!(result.is_err());
    }
}
