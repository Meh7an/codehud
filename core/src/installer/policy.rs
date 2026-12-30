//! The admin's settings about hooks, from one source or several files layered in order, and the
//! system's own policy: on macOS the managed preferences a configuration profile delivers in the
//! `com.anthropic.claudecode` domain, with the same top-level keys as `managed-settings.json`.

use serde_json::{Map, Value};

use super::{Block, DISABLE_ALL_HOOKS, MANAGED_HOOKS_ONLY, PolicySource, SOURCES_BEHAVIOR};

const MERGE: &str = "merge";

/// What one admin source says about hooks, each key with the place that set it last.
#[derive(Debug, Clone, Default)]
pub(super) struct Hooks {
    managed_only: Option<(bool, PolicySource)>,
    turned_off: Option<(bool, PolicySource)>,
    /// Whether the source sets `managedSourcesBehavior` to `merge`.
    pub(super) merge: bool,
}

impl Hooks {
    /// Lays the keys `settings` sets from `source` over the ones already read.
    pub(super) fn overlay(&mut self, settings: &Map<String, Value>, source: &PolicySource) {
        if let Some(Value::Bool(value)) = settings.get(MANAGED_HOOKS_ONLY) {
            self.managed_only = Some((*value, source.clone()));
        }
        if let Some(Value::Bool(value)) = settings.get(DISABLE_ALL_HOOKS) {
            self.turned_off = Some((*value, source.clone()));
        }
        if let Some(Value::String(value)) = settings.get(SOURCES_BEHAVIOR) {
            self.merge = value == MERGE;
        }
    }

    /// The block these settings make, if any; only managed hooks wins over hooks turned off.
    pub(super) fn block(&self) -> Option<Block> {
        match (&self.managed_only, &self.turned_off) {
            (Some((true, source)), _) => Some(Block::ManagedHooksOnly {
                source: source.clone(),
            }),
            (_, Some((true, source))) => Some(Block::HooksTurnedOff {
                source: source.clone(),
                managed: true,
            }),
            _ => None,
        }
    }
}

/// What `settings`, all from `source`, say about hooks.
pub(super) fn hooks(settings: &Map<String, Value>, source: &PolicySource) -> Hooks {
    let mut hooks = Hooks::default();
    hooks.overlay(settings, source);
    hooks
}

/// The policy keys the installer reads that a configuration profile forces, or `None` when it
/// forces none of them. Values the user set in the domain without a profile are not policy and
/// are left out.
#[cfg(target_os = "macos")]
pub(super) fn system_policy() -> Option<Map<String, Value>> {
    use objc2_core_foundation::{
        CFBoolean, CFPreferencesAppValueIsForced, CFPreferencesCopyAppValue, CFString,
    };

    use super::POLICY_DOMAIN;

    let domain = CFString::from_static_str(POLICY_DOMAIN);
    let mut policy = Map::new();
    for key in [MANAGED_HOOKS_ONLY, DISABLE_ALL_HOOKS, SOURCES_BEHAVIOR] {
        let name = CFString::from_static_str(key);
        if !CFPreferencesAppValueIsForced(&name, &domain) {
            continue;
        }
        let Some(value) = CFPreferencesCopyAppValue(&name, &domain) else {
            continue;
        };
        if let Some(flag) = value.downcast_ref::<CFBoolean>() {
            policy.insert(key.to_owned(), Value::Bool(flag.as_bool()));
        } else if let Some(text) = value.downcast_ref::<CFString>() {
            policy.insert(key.to_owned(), Value::String(text.to_string()));
        }
    }
    (!policy.is_empty()).then_some(policy)
}

/// Windows' registry policy comes with M6.1; Linux has no system policy for Claude Code.
#[cfg(not(target_os = "macos"))]
pub(super) fn system_policy() -> Option<Map<String, Value>> {
    None
}
