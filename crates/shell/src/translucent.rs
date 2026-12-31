//! TranslucentTB appearance profiles. Parsing is transactional: no config changes on error.
use lunet_core::i18n::tr;
use crate::{
    app::{App, Tick},
    jobs::{Link, Msg},
    state::State,
    views::topic,
};
use serde_json::{Value as Json, json};
use lunet_core::config::{Config, Island, Strip, StripStyle, WindowKey, WindowRule, WindowRules};
use lunet_platform::{util, wins};
use std::path::Path;

const SCENES: [&str; 7] = [
    "desktop_appearance",
    "visible_window_appearance",
    "maximized_window_appearance",
    "start_opened_appearance",
    "search_opened_appearance",
    "task_view_opened_appearance",
    "battery_saver_appearance",
];
const KINDS: [&str; 3] = ["window_class", "process_name", "window_title"];
const HOST: [&str; 6] = ["hide_tray", "disable_saving", "verbosity", "language", "use_xaml_context_menu", "copy_dlls"];

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Profile {
    scenes: [Strip; 7],
    rules: WindowRules,
    desktop: bool,
}
impl Profile {
    pub fn from(c: &Config) -> Self {
        Self { scenes: c.bar.backgrounds, rules: c.bar.window_rules.clone(), desktop: c.bar.order.contains(&Island::ShowDesktop) }
    }
    pub fn apply(&self, c: &mut Config) {
        c.bar.backgrounds = self.scenes;
        c.bar.window_rules = self.rules.clone();
        c.bar.order.retain(|x| *x != Island::ShowDesktop);
        if self.desktop {
            c.bar.order.push(Island::ShowDesktop);
        }
    }
    fn decode(root: &Json) -> Option<Self> {
        if !SCENES.iter().any(|key| root.get(*key).is_some()) && !root["ignored_windows"].is_object() {
            return None;
        }
        let mut profile = Self::default();
        for (n, key) in SCENES.iter().enumerate() {
            let Some(item) = root.get(*key) else {
                profile.scenes[n].enabled = n == 0;
                continue;
            };
            profile.scenes[n] = appearance(item)?;
            if n == 0 {
                profile.scenes[n].enabled = true;
            }
            if !matches!(n, 1 | 2) {
                continue;
            }
            let Some(groups) = item.get("rules") else { continue };
            groups.as_object()?;
            for kind in KINDS {
                let Some(entries) = groups.get(kind) else { continue };
                for (name, rule) in entries.as_object()? {
                    if name.trim().is_empty() {
                        return None;
                    }
                    let inactive = match rule.get("inactive") {
                        Some(j) => Some(appearance(j)?),
                        None => None,
                    };
                    profile.rules.overrides.push(WindowRule { key: WindowKey { kind: kind.into(), value: name.clone() }, maximized: n == 2, active: appearance(rule)?, inactive });
                }
            }
        }
        profile.desktop = profile.scenes.iter().any(|b| b.enabled && b.peek);
        if let Some(ignore) = root.get("ignored_windows") {
            ignore.as_object()?;
            for kind in KINDS {
                if let Some(items) = ignore.get(kind) {
                    for name in items.as_array()? {
                        let value = name.as_str()?.to_string();
                        if value.trim().is_empty() {
                            return None;
                        }
                        profile.rules.ignored.push(WindowKey { kind: kind.into(), value });
                    }
                }
            }
        }
        let mut host = json!({});
        for key in HOST {
            if let Some(v) = root.get(key) {
                host[key] = v.clone();
            }
        }
        profile.rules.host = host.to_string();
        Some(profile)
    }
    fn encode(&self) -> Json {
        let mut root = serde_json::from_str::<Json>(&self.rules.host).ok().filter(Json::is_object).unwrap_or(json!({}));
        root["$schema"] = json!("https://TranslucentTB.github.io/settings.schema.json");
        for (n, name) in SCENES.iter().enumerate() {
            let b = self.scenes[n];
            let mut scene = encode_strip(b);
            if n > 0 {
                scene["enabled"] = json!(b.enabled);
            }
            if !self.desktop {
                scene["show_peek"] = json!(false);
            }
            if matches!(n, 1 | 2) {
                for kind in KINDS {
                    scene["rules"][kind] = json!({});
                }
                for r in self.rules.overrides.iter().filter(|r| r.maximized == (n == 2)) {
                    let mut rule = encode_strip(r.active);
                    if let Some(other) = r.inactive {
                        rule["inactive"] = encode_strip(other);
                    }
                    scene["rules"][&r.key.kind][&r.key.value] = rule;
                }
            }
            root[name] = scene;
        }
        for kind in KINDS {
            root["ignored_windows"][kind] = json!(self.rules.ignored.iter().filter(|k| k.kind == kind).map(|k| &k.value).collect::<Vec<_>>());
        }
        root
    }
}

fn rgba(text: &str) -> Option<[u8; 4]> {
    let text = text.trim().strip_prefix('#')?;
    if !text.is_ascii() || !matches!(text.len(), 3 | 4 | 6 | 8) {
        return None;
    }
    let step = if text.len() < 5 { 1 } else { 2 };
    let mut bytes = [255; 4];
    for (index, i) in (0..text.len()).step_by(step).enumerate() {
        let n = u8::from_str_radix(&text[i..i + step], 16).ok()?;
        bytes[index] = if step == 1 { n * 17 } else { n };
    }
    Some(bytes)
}
fn appearance(j: &Json) -> Option<Strip> {
    j.as_object()?;
    let mut b = Strip::default();
    if let Some(accent) = j.get("accent") {
        b.style = match accent.as_str()? {
            "normal" => StripStyle::Adaptive,
            "clear" => StripStyle::Clear,
            "opaque" => StripStyle::Opaque,
            "blur" => StripStyle::Blur,
            "acrylic" => StripStyle::Acrylic,
            _ => return None,
        };
    }
    if let Some(c) = j.get("color") {
        b.color = Some(rgba(c.as_str()?)?);
    }
    if let Some(x) = j.get("show_line") {
        b.border = x.as_bool()?;
    }
    if let Some(x) = j.get("show_peek") {
        b.peek = x.as_bool()?;
    }
    if let Some(x) = j.get("enabled") {
        b.enabled = x.as_bool()?;
    }
    if let Some(x) = j.get("blur_radius") {
        let v = x.as_f64()?;
        if !(0.0..=750.0).contains(&v) {
            return None;
        }
        b.blur_radius = v as f32;
    }
    Some(b)
}
fn encode_strip(b: Strip) -> Json {
    use StripStyle::*;
    let accent = match b.style {
        Adaptive => "normal",
        Clear => "clear",
        Opaque | Accent => "opaque",
        Blur => "blur",
        Acrylic => "acrylic",
    };
    let mut j = json!({"accent":accent,"show_line":b.border,"show_peek":b.peek,"blur_radius":b.blur_radius});
    if let Some([r, g, b, a]) = b.color {
        j["color"] = json!(format!("#{r:02X}{g:02X}{b:02X}{a:02X}"));
    }
    j
}

// Accept the comments and trailing commas in hand-edited TTB files without touching strings.
fn clean(src: &str) -> Option<String> {
    let mut chars = src.chars().peekable();
    let mut out = String::new();
    let mut string = false;
    let mut comma = None;
    while let Some(c) = chars.next() {
        if string {
            out.push(c);
            if c == '\\' {
                out.push(chars.next()?);
            } else if c == '"' {
                string = false;
            }
        } else if c == '/' && chars.peek() == Some(&'/') {
            for n in chars.by_ref() {
                if n == '\n' {
                    break;
                }
            }
            out.push(' ');
        } else if c == '/' && chars.peek() == Some(&'*') {
            chars.next();
            loop {
                if chars.next()? == '*' && chars.peek() == Some(&'/') {
                    chars.next();
                    break;
                }
            }
            out.push(' ');
        } else {
            if matches!(c, ']' | '}') {
                if let Some(i) = comma {
                    out.truncate(i);
                }
            }
            if !c.is_whitespace() {
                comma = (c == ',').then_some(out.len());
            }
            string = c == '"';
            out.push(c);
        }
    }
    Some(out)
}

fn matches_key(k: &WindowKey, title: &str, exe: &str, class: &str) -> bool {
    match k.kind.as_str() {
        "window_class" => class == k.value,
        "process_name" => exe.eq_ignore_ascii_case(&k.value),
        "window_title" => title.contains(&k.value),
        _ => false,
    }
}
impl State {
    pub fn strip_windows(&self, monitor: isize) -> (bool, bool, [Option<Strip>; 2]) {
        let rules = &self.cfg.bar.window_rules;
        let need_class = rules.ignored.iter().any(|k| k.kind == "window_class") || rules.overrides.iter().any(|r| r.key.kind == "window_class");
        let mut found = [false; 2];
        let mut styles = [None; 2];
        for w in self.wins.iter().filter(|w| w.monitor == monitor && !w.minimized) {
            let exe = w.exe.rsplit(['\\', '/']).next().unwrap_or("");
            let class = if need_class { wins::class_name(w.hwnd) } else { String::new() };
            let matches = |k: &WindowKey| matches_key(k, &w.title, exe, &class);
            if rules.ignored.iter().any(matches) {
                continue;
            }
            let max = wins::maximized(w.hwnd);
            if !max && wins::capture_surface(w) { continue; }
            for i in 0..=max as usize {
                if found[i] {
                    continue;
                }
                found[i] = true;
                if let Some(rule) = rules.overrides.iter().find(|r| r.maximized == (i == 1) && matches(&r.key)) {
                    styles[i] = Some(if w.hwnd == self.active { rule.active } else { rule.inactive.unwrap_or(rule.active) });
                }
            }
            if max {
                break;
            }
        }
        (found[0], found[1], styles)
    }
}

fn read(path: &Path) -> Option<Profile> {
    if path.extension()?.to_str()?.eq_ignore_ascii_case("json") && path.metadata().ok()?.len() <= 1024 * 1024 {
        let text = lunet_core::store::read(path)?;
        return Profile::decode(&serde_json::from_str(&clean(&text)?).ok()?);
    }
    None
}
pub fn choose(link: Link) {
    util::thread("ttb-import", move || {
        if let Some(path) = util::open_json_dialog() {
            link.send(Msg::Background(read(&path).map(Box::new).ok_or_else(|| tr("Check the format of settings.json").into())));
        }
    });
}
impl App {
    pub fn apply_background(&mut self, result: Result<Box<Profile>, String>) {
        match result {
            Ok(profile) => {
                self.st.previous_background = Some(Profile::from(&self.st.cfg));
                let host = serde_json::from_str::<Json>(&profile.rules.host).unwrap_or_default();
                if host["disable_saving"] == true && self.st.preview_background.is_none() {
                    self.preview_background();
                }
                self.set(|c| profile.apply(c));
                self.say("TranslucentTB", tr("Profile applied"));
            }
            Err(e) => self.say(tr("Could not load the background"), &e),
        }
        self.dirty |= topic::VIEW;
    }
    pub fn undo_background(&mut self) {
        if let Some(profile) = self.st.previous_background.take() {
            self.set(|c| profile.apply(c));
            self.dirty |= topic::VIEW;
        }
    }
    pub fn preview_background(&mut self) {
        if self.st.preview_background.take().is_none() {
            self.st.preview_background = Some(Profile::from(&self.st.cfg));
        } else {
            self.unsaved.config = true;
            self.after(Tick::Save, 0);
        }
        self.dirty |= topic::VIEW;
    }
    pub fn export_background(&mut self) {
        let mut data = Profile::from(&self.st.cfg).encode();
        data["disable_saving"] = json!(self.st.preview_background.is_some());
        if self.st.cfg.general.language != "auto" {
            data["language"] = json!(self.st.cfg.general.language);
        }
        let name = format!("TranslucentTB-{}.json", std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default().as_millis());
        let path = crate::app::file(&name);
        if !path.exists() && lunet_core::store::save(&path, &data).is_ok() {
            util::thread("ttb-export", move || util::reveal(&path.to_string_lossy()));
        } else {
            self.say("TranslucentTB", tr("Could not save the profile"));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn appearance_and_exclusions_roundtrip() {
        let input = r##"{
            // profile
            "desktop_appearance":{"accent":"clear","color":"#0123","show_peek":false},
            "visible_window_appearance":{"enabled":true,"blur_radius":16,"rules":{"window_title":{
                "http://host":{"accent":"acrylic","inactive":{"accent":"opaque","color":"#FF8000"}}
            }}},
            "ignored_windows":{"process_name":["Chat.exe",]}, /* done */
            "copy_dlls":false,
        }"##;
        let p = Profile::decode(&serde_json::from_str(&clean(input).unwrap()).unwrap()).unwrap();
        assert_eq!(p.scenes[0].color, Some([0, 17, 34, 51]));
        assert_eq!(p.rules.overrides[0].inactive.unwrap().color, Some([255, 128, 0, 255]));
        assert!(matches_key(&p.rules.ignored[0], "", "CHAT.EXE", ""));
        assert!(matches_key(&p.rules.overrides[0].key, "abc http://host/a", "", ""));
        assert_eq!(p, Profile::decode(&p.encode()).unwrap());
        let mut cfg = Config::default();
        for continuous in [true, false] {
            cfg.bar.continuous = continuous;
            p.apply(&mut cfg);
            assert_eq!(cfg.bar.continuous, continuous);
        }
        let file = std::env::temp_dir().join(format!("ttb-test-{}.toml", std::process::id()));
        cfg.save(&file).unwrap();
        assert_eq!(Profile::from(&Config::load(&file)), p);
        std::fs::remove_file(file).unwrap();
    }
    #[test]
    fn malformed_appearance_cannot_overwrite_settings() {
        assert!(Profile::decode(&json!({"desktop_appearance":{"color":"#xyz"}})).is_none());
        assert!(Profile::decode(&json!({"desktop_appearance":{"blur_radius":800}})).is_none());
        assert!(Profile::decode(&json!({"desktop_appearance":{"enabled":"yes"}})).is_none());
        assert!(Profile::decode(&json!({})).is_none());
    }
}
