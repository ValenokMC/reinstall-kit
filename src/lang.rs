//! Texts. Both languages are compiled into the program from assets/lang/*.json.
use std::collections::HashMap;
use std::fmt::Display;
#[cfg(not(test))]
use std::sync::RwLock;

#[cfg(not(test))]
static TABLE: RwLock<Option<HashMap<String, String>>> = RwLock::new(None);

// In tests every test thread has its own language, so tests that switch it (the window tests) do not
// change what the others see (the core tests read the keys themselves, with no language set).
#[cfg(test)]
thread_local! {
    static TABLE: std::cell::RefCell<Option<HashMap<String, String>>> = const { std::cell::RefCell::new(None) };
}

#[cfg(not(test))]
fn set_table(map: HashMap<String, String>) {
    *TABLE.write().unwrap_or_else(|e| e.into_inner()) = Some(map);
}
#[cfg(test)]
fn set_table(map: HashMap<String, String>) {
    TABLE.with(|t| *t.borrow_mut() = Some(map));
}
#[cfg(not(test))]
fn with_table<R>(f: impl FnOnce(Option<&HashMap<String, String>>) -> R) -> R {
    f(TABLE.read().unwrap_or_else(|e| e.into_inner()).as_ref())
}
#[cfg(test)]
fn with_table<R>(f: impl FnOnce(Option<&HashMap<String, String>>) -> R) -> R {
    TABLE.with(|t| f(t.borrow().as_ref()))
}

const RU: &str = include_str!("../assets/lang/ru.json");
const EN: &str = include_str!("../assets/lang/en.json");

/// `choice` is "auto", "ru" or "en". "auto" means Russian when either the Windows display
/// language or the regional format is Russian, otherwise English.
pub fn init(choice: &str) {
    let lang = match choice {
        "ru" | "en" => choice,
        _ => {
            if crate::sys::system_is_russian() {
                "ru"
            } else {
                "en"
            }
        }
    };
    let text = if lang == "ru" { RU } else { EN };
    let map: HashMap<String, String> = serde_json::from_str(text).unwrap_or_default();
    set_table(map);
}

pub fn has(key: &str) -> bool {
    with_table(|m| m.map(|m| m.contains_key(key)).unwrap_or(false))
}

/// Russian or English plural from "один|два|пять".
pub fn plural(n: usize, key: &str) -> String {
    let forms: Vec<String> = t(key).split('|').map(|s| s.to_string()).collect();
    let i = if t("ui.lang") == "ru" {
        let (m, h) = (n % 10, n % 100);
        if m == 1 && h != 11 {
            0
        } else if (2..=4).contains(&m) && !(12..=14).contains(&h) {
            1
        } else {
            2
        }
    } else if n == 1 {
        0
    } else {
        1
    };
    format!("{} {}", n, forms.get(i).or(forms.last()).cloned().unwrap_or_default())
}

pub fn t(key: &str) -> String {
    with_table(|m| m.and_then(|m| m.get(key).cloned())).unwrap_or_else(|| key.to_string())
}

/// Replaces {0}, {1}, ... with the arguments.
pub fn tf(key: &str, args: &[&dyn Display]) -> String {
    let mut s = t(key);
    for (i, a) in args.iter().enumerate() {
        s = s.replace(&format!("{{{}}}", i), &a.to_string());
    }
    s
}

#[macro_export]
macro_rules! tr {
    ($key:expr) => { $crate::lang::t($key) };
    ($key:expr, $($arg:expr),+ $(,)?) => { $crate::lang::tf($key, &[$(&$arg as &dyn std::fmt::Display),+]) };
}

/// "40 s", "3 min", "1 h 05 min" (a quick copy used to say "took 0 min").
pub fn fmt_duration(secs: u64) -> String {
    if secs < 60 {
        return tf("dur.s", &[&secs.max(1)]);
    }
    let mins = (secs + 30) / 60;
    if mins < 60 {
        tf("dur.m", &[&mins])
    } else {
        tf("dur.hm", &[&(mins / 60), &format!("{:02}", mins % 60)])
    }
}

pub fn fmt_size(b: u64) -> String {
    let b = b as f64;
    if b >= 1099511627776.0 {
        format!("{:.1} {}", b / 1099511627776.0, t("u.tb")).replace('.', &t("u.dec"))
    } else if b >= 1073741824.0 {
        format!("{:.1} {}", b / 1073741824.0, t("u.gb")).replace('.', &t("u.dec"))
    } else if b >= 1048576.0 {
        format!("{:.0} {}", b / 1048576.0, t("u.mb"))
    } else if b > 0.0 && b < 1024.0 {
        format!("1 {}", t("u.kb"))
    } else {
        format!("{:.0} {}", b / 1024.0, t("u.kb"))
    }
}

/// The language is one for the whole program: tests that switch it or read texts take turns.
#[cfg(test)]
pub fn test_lock() -> std::sync::MutexGuard<'static, ()> {
    static LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());
    LOCK.lock().unwrap_or_else(|e| e.into_inner())
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    fn keys(text: &str) -> BTreeSet<String> {
        let map: serde_json::Map<String, serde_json::Value> = serde_json::from_str(text).expect("valid JSON");
        map.keys().cloned().collect()
    }

    #[test]
    fn sizes_reach_terabytes() {
        let _l = super::test_lock();
        super::init("ru");
        assert_eq!(super::fmt_size(6327 * 1024 * 1024 * 1024), "6,2 ТБ");
        assert_eq!(super::fmt_size(55_600 * 1024 * 1024), "54,3 ГБ");
        assert_eq!(super::fmt_size(300 * 1024 * 1024), "300 МБ");
        assert_eq!(super::fmt_size(500), "1 КБ");
        assert_eq!(super::fmt_size(0), "0 КБ");
        super::init("en");
        assert_eq!(super::fmt_size(6327 * 1024 * 1024 * 1024), "6.2 TB");
        assert_eq!(super::fmt_size(8 * 1024 * 1024 * 1024 * 1024), "8.0 TB");
        super::init("ru");
    }

    #[test]
    fn durations_read_well() {
        use super::fmt_duration;
        crate::lang::init("ru");
        assert_eq!(fmt_duration(0), "1 с");
        assert_eq!(fmt_duration(42), "42 с");
        assert_eq!(fmt_duration(89), "1 мин");
        assert_eq!(fmt_duration(91), "2 мин");
        assert_eq!(fmt_duration(3599), "1 ч 00 мин");
        assert_eq!(fmt_duration(3600 + 5 * 60), "1 ч 05 мин");
        crate::lang::init("en");
        assert_eq!(fmt_duration(42), "42 s");
    }

    #[test]
    fn both_languages_have_the_same_keys() {
        let (ru, en) = (keys(super::RU), keys(super::EN));
        let only_ru: Vec<_> = ru.difference(&en).collect();
        let only_en: Vec<_> = en.difference(&ru).collect();
        assert!(only_ru.is_empty() && only_en.is_empty(), "only in ru.json: {only_ru:?}; only in en.json: {only_en:?}");
        for (name, text) in [("ru", super::RU), ("en", super::EN)] {
            let map: serde_json::Map<String, serde_json::Value> = serde_json::from_str(text).unwrap();
            for (k, v) in map {
                assert!(v.as_str().is_some_and(|s| !s.trim().is_empty()), "{name}.json: {k} is empty");
            }
        }
    }

    /// Every key written out in the code as tr!("...") is in both files.
    #[test]
    fn every_key_used_in_the_code_exists() {
        let (ru, en) = (keys(super::RU), keys(super::EN));
        let mut missing = vec![];
        let mut dirs = vec![std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("src")];
        while let Some(d) = dirs.pop() {
            for e in std::fs::read_dir(&d).unwrap().flatten() {
                let p = e.path();
                if p.is_dir() {
                    dirs.push(p);
                    continue;
                }
                if p.extension().map_or(true, |x| x != "rs") {
                    continue;
                }
                let src = std::fs::read_to_string(&p).unwrap();
                for (i, _) in src.match_indices("tr!(\"") {
                    // Not the end of another macro's name (include_str!).
                    if src[..i].chars().next_back().is_some_and(|c| c.is_alphanumeric() || c == '_') {
                        continue;
                    }
                    let rest = &src[i + 5..];
                    let Some(end) = rest.find('"') else { continue };
                    let key = &rest[..end];
                    if !key.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '.' || c == '_') || !key.chars().any(|c| c.is_ascii_lowercase()) || !key.contains('.') {
                        continue;
                    }
                    if !ru.contains(key) || !en.contains(key) {
                        missing.push(format!("{}: {key}", p.file_name().unwrap().to_string_lossy()));
                    }
                }
            }
        }
        assert!(missing.is_empty(), "keys missing from ru.json/en.json: {missing:?}");
    }
}
