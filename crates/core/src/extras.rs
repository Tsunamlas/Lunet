//! Local settings for the optional taskbar tools. No clipboard data, captured
//! audio, window handles, notification bodies or runtime history are persisted.
use crate::config::Island;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Preferences {
    pub mixes: Vec<Mix>,
    pub words: Vec<Replacement>,
    /// US cents, independent of display currency. A zero threshold is disabled.
    pub budgets: [u32; 2],
    pub modes: [Mode; 3],
    /// For each display, including the empty key (all screens), compact first,
    /// then overflow. Anything else keeps its regular size for as long as possible.
    pub priorities: BTreeMap<String, Priorities>,
    pub shortcut: bool,
    pub shelf_options: BTreeSet<String>,
    pub disable_shake: bool,
    pub disable_shelf_key: bool,
    pub shelf_key: Option<(u32, u16)>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub shelf_frame: Option<(String, [i32; 4])>,
}
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Mix {
    pub name: String,
    pub output: String,
    pub levels: BTreeMap<String, u8>,
}
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Mode {
    pub workspace: String,
    pub mix: String,
    pub private: bool,
    pub hidden: Vec<Island>,
}
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Priorities {
    pub compact: Vec<Island>,
    pub overflow: Vec<Island>,
}
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Replacement {
    pub lang: String,
    pub from: String,
    pub to: String,
}
fn valid(s: &str, limit: usize) -> bool {
    !s.trim().is_empty() && s.len() <= limit && !s.chars().any(char::is_control)
}
fn widgets(v: &mut Vec<Island>) {
    let mut seen = BTreeSet::new();
    v.retain(|i| Island::ALL.contains(i) && !matches!(i, Island::Apps | Island::ShowDesktop) && seen.insert(*i));
}
impl Preferences {
    pub fn empty(&self) -> bool {
        self == &Self::default()
    }
    pub fn repair(&mut self) {
        let mut names = BTreeSet::new();
        self.mixes.truncate(24);
        self.mixes.retain_mut(|m| {
            m.levels.retain(|key, v| valid(key, 2048) && *v <= 100);
            !m.levels.is_empty() && m.levels.len() <= 128 && valid(&m.name, 192) && (m.output.is_empty() || valid(&m.output, 1024)) && names.insert(m.name.to_lowercase())
        });
        self.words.truncate(256);
        names.clear();
        self.words.retain(|w| valid(&w.lang, 32) && valid(&w.from, 256) && valid(&w.to, 512) && w.from != w.to && names.insert(format!("{}:{}", w.lang, w.from.trim().to_lowercase())));
        for mode in &mut self.modes {
            widgets(&mut mode.hidden);
            if !valid(&mode.mix, 192) {
                mode.mix.clear()
            }
            if !valid(&mode.workspace, 2048) {
                mode.workspace.clear()
            }
        }
        let mut remaining = 32;
        self.priorities.retain(|id, p| {
            widgets(&mut p.compact);
            widgets(&mut p.overflow);
            p.compact.retain(|i| !p.overflow.contains(i));
            if remaining == 0 || (!id.is_empty() && !valid(id, 512)) || p == &Priorities::default() {
                return false;
            }
            remaining -= 1;
            true
        });
        for limit in &mut self.budgets {
            *limit = (*limit).min(100_000_000)
        }
    }
}

/// Apply the longest rule once, to whole words, preserving the original UTF-8
/// offsets (Unicode lowercasing can change the number of bytes). Never rewrite
/// inserted text, e-mail addresses, or URI tokens.
pub fn substitute(words: &[Replacement], lang: &str, text: &str) -> String {
    let mut rules: Vec<_> = words.iter().filter(|r| r.lang == lang && !r.from.trim().is_empty()).map(|r| (r.from.trim().to_lowercase(), r.from.trim().chars().count(), &r.to)).collect();
    if rules.is_empty() {
        return text.into();
    }
    rules.sort_by_key(|(_, len, _)| std::cmp::Reverse(*len));
    let word = |c: char| c.is_alphanumeric() || matches!(c, '_' | '\'' | '’' | 'ʼ');
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    let mut boundary = true;
    while let Some(ch) = rest.chars().next() {
        if boundary && !ch.is_whitespace() {
            let token = rest.split_whitespace().next().unwrap_or_default();
            if token.contains("://") || token.contains('@') || token.contains('\\') {
                out.push_str(token);
                rest = &rest[token.len()..];
                boundary = true;
                continue;
            }
            let first = ch.to_lowercase().next().unwrap_or(ch);
            if let Some((n, repl)) = rules.iter().find_map(|(key, count, value)| {
                if *count > rest.len() || !key.starts_with(first) {
                    return None;
                }
                let end = rest.char_indices().nth(*count).map_or(rest.len(), |(i, _)| i);
                if rest[end..].chars().next().is_some_and(word) || rest[..end].to_lowercase() != *key {
                    return None;
                }
                Some((end, *value))
            }) {
                out.push_str(repl);
                rest = &rest[n..];
                boundary = false;
                continue;
            }
        }
        out.push(ch);
        rest = &rest[ch.len_utf8()..];
        boundary = !word(ch);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn dictionary_language_whole_words_and_longest_match() {
        let words = [("лю нет", "Lunet"), ("лю", "short"), ("Lunet", "other")].map(|(from, to)| Replacement { lang: "uk".into(), from: from.into(), to: to.into() });
        assert_eq!(substitute(&words, "uk", "ЛЮ нет, люди лю! https://a/лю"), "Lunet, люди short! https://a/лю");
        assert_eq!(substitute(&words, "cs", "лю нет"), "лю нет");
        assert_eq!(substitute(&words, "uk", "лю@a.example"), "лю@a.example");
    }
    #[test]
    #[ignore = "reads a specified local profile without writing it"]
    fn existing_profile_accepts_all_optional_tools() {
        use crate::{config::Config, tools::Feature};
        let path = std::env::var_os("LUNET_TEST_PROFILE").expect("provide a profile copy for this test");
        let text = std::fs::read_to_string(path).unwrap();
        let root = text.parse::<toml::Table>().ok().expect("profile must be valid TOML");
        let old = Config::parse(&text);
        let mut cfg = old.clone();
        assert!(cfg.general.welcomed);
        if let Some(list) = root.get("tools").and_then(|t| t.get("enabled")).and_then(|v| v.as_array()) {
            assert_eq!(cfg.tools.enabled.len(), list.len());
        }
        for f in Feature::ALL {
            cfg.tools.enable(f, true);
        }
        cfg.repair();
        let saved = toml::to_string_pretty(&cfg).unwrap();
        let mut copy = Config::parse(&saved);
        assert!(Feature::ALL.into_iter().all(|f| copy.on(f)));
        for f in Feature::ALL {
            copy.tools.enable(f, old.on(f));
        }
        copy.repair();
        assert!(copy == old, "tool round trip must preserve the existing user profile");
    }
    #[test]
    fn local_preferences_round_trip_without_changing_legacy_defaults() {
        let mut c = crate::config::Config::default();
        assert!(!toml::to_string(&c).unwrap().contains("tools.extras"));
        let p = &mut c.tools.extras;
        p.budgets = [1000, 2500];
        p.shelf_key = Some((3, 0x46));
        p.shelf_frame = Some(("DISPLAY2".to_owned(), [240, 81, 617, 322]));
        p.modes[1].hidden = vec![Island::Ai, Island::Ai, Island::Apps];
        p.mixes.push(Mix { name: "Test".into(), levels: [("a.exe".into(), 33)].into(), ..Default::default() });
        p.repair();
        assert_eq!(p.modes[1].hidden, [Island::Ai]);
        assert_eq!(crate::config::Config::parse(&toml::to_string(&c).unwrap()).tools.extras, c.tools.extras);
    }
}
