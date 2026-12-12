//! Runtime-switchable translations.
//!
//! A language is a flat JSON object `{ "key": "text", ... }` plus optional
//! `"_name"` (native language name). Built-in languages are embedded in the exe;
//! extra or overriding ones are loaded from `<exe dir>\locales\*.json` and
//! `%APPDATA%\DisplayControlLite\locales\*.json`, so adding a language needs no rebuild.
//! Missing keys fall back to English, then to the key itself.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

const BUILTIN: &[(&str, &str)] = &[
    ("en", include_str!("../../locales/en.json")),
    ("ru", include_str!("../../locales/ru.json")),
    ("de", include_str!("../../locales/de.json")),
    ("es", include_str!("../../locales/es.json")),
    ("fr", include_str!("../../locales/fr.json")),
    ("hi", include_str!("../../locales/hi.json")),
    ("id", include_str!("../../locales/id.json")),
    ("it", include_str!("../../locales/it.json")),
    ("ja", include_str!("../../locales/ja.json")),
    ("ko", include_str!("../../locales/ko.json")),
    ("pt", include_str!("../../locales/pt.json")),
    ("th", include_str!("../../locales/th.json")),
    ("tr", include_str!("../../locales/tr.json")),
    ("zh-CN", include_str!("../../locales/zh-CN.json")),
    ("zh-TW", include_str!("../../locales/zh-TW.json")),
];

pub struct Language {
    pub code: String,
    pub name: String,
    strings: HashMap<String, String>,
}

pub struct I18n {
    languages: Vec<Language>,
    current: usize,
    fallback: usize,
}

fn parse(code: &str, json: &str) -> Option<Language> {
    let strings: HashMap<String, String> = serde_json::from_str(json).ok()?;
    let name = strings.get("_name").cloned().unwrap_or_else(|| code.to_string());
    Some(Language { code: code.to_string(), name, strings })
}

fn user_dirs() -> Vec<PathBuf> {
    let mut v = Vec::new();
    if let Some(dir) = std::env::current_exe().ok().and_then(|p| p.parent().map(Path::to_path_buf)) {
        v.push(dir.join("locales"));
    }
    v.push(crate::config::data_dir().join("locales"));
    v
}

impl I18n {
    pub fn load() -> Self {
        let mut languages: Vec<Language> = BUILTIN.iter().filter_map(|(c, j)| parse(c, j)).collect();
        for dir in user_dirs() {
            let Ok(rd) = std::fs::read_dir(&dir) else { continue };
            for e in rd.flatten() {
                let p = e.path();
                if p.extension().and_then(|s| s.to_str()) != Some("json") {
                    continue;
                }
                let code = p.file_stem().and_then(|s| s.to_str()).unwrap_or_default().to_string();
                let Some(lang) = std::fs::read_to_string(&p).ok().and_then(|j| parse(&code, &j)) else { continue };
                match languages.iter_mut().find(|l| l.code.eq_ignore_ascii_case(&code)) {
                    // a user file overrides individual strings of a built-in language
                    Some(existing) => {
                        existing.strings.extend(lang.strings);
                        if let Some(n) = existing.strings.get("_name") {
                            existing.name = n.clone();
                        }
                    }
                    None => languages.push(lang),
                }
            }
        }
        let fallback = languages.iter().position(|l| l.code == "en").unwrap_or(0);
        I18n { languages, current: fallback, fallback }
    }

    pub fn languages(&self) -> &[Language] {
        &self.languages
    }

    pub fn current_code(&self) -> &str {
        &self.languages[self.current].code
    }

    pub fn current_index(&self) -> usize {
        self.current
    }

    /// Select by code; `"auto"` picks the Windows UI language.
    pub fn select(&mut self, code: &str) {
        let code = if code.is_empty() || code == "auto" { system_language() } else { code.to_string() };
        let find = |c: &str| self.languages.iter().position(|l| l.code.eq_ignore_ascii_case(c));
        let primary = code.split('-').next().unwrap_or("");
        self.current = find(&code).or_else(|| find(primary)).unwrap_or(self.fallback);
    }

    pub fn select_index(&mut self, i: usize) {
        if i < self.languages.len() {
            self.current = i;
        }
    }

    pub fn t(&self, key: &str) -> String {
        self.languages[self.current]
            .strings
            .get(key)
            .or_else(|| self.languages[self.fallback].strings.get(key))
            .cloned()
            .unwrap_or_else(|| key.to_string())
    }
}

#[cfg(windows)]
fn system_language() -> String {
    use windows_sys::Win32::Globalization::GetUserDefaultLocaleName;
    let mut buf = [0u16; 85];
    let n = unsafe { GetUserDefaultLocaleName(buf.as_mut_ptr(), buf.len() as i32) };
    if n > 1 {
        let s = String::from_utf16_lossy(&buf[..n as usize - 1]);
        // zh-Hans-CN / zh-Hant-TW -> zh-CN / zh-TW
        if s.starts_with("zh") {
            return if s.contains("Hant") || s.ends_with("TW") || s.ends_with("HK") { "zh-TW" } else { "zh-CN" }.into();
        }
        return s;
    }
    "en".into()
}

#[cfg(not(windows))]
fn system_language() -> String {
    "en".into()
}
