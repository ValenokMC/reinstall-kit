//! Windows environment inventory. Never log registry values.
use crate::{sys, tr};
use serde::{Deserialize, Serialize};
use std::{
    collections::HashSet,
    fs,
    io::{self, Write},
    path::{Path, PathBuf},
};
use winreg::{
    enums::*,
    types::{FromRegValue, ToRegValue},
    RegKey,
};

#[derive(Serialize, Deserialize)]
struct Variable {
    name: String,
    expand: bool,
    value: String,
}
impl Variable {
    fn keep(&self) -> bool {
        let n = self.name.trim().to_ascii_lowercase();
        !matches!(n.as_str(), "" | "temp" | "tmp")
            && !n.starts_with("onedrive")
            && !self.value.trim().is_empty()
            && !self.name.contains(['=', '\0'])
            && !self.value.contains('\0')
    }
}

fn merge_path(current: &str, saved: &str) -> String {
    let mut seen = HashSet::new();
    current
        .split(';')
        .chain(saved.split(';'))
        .map(str::trim)
        .filter(|s| !s.is_empty() && seen.insert(s.trim_end_matches('\\').to_lowercase()))
        .collect::<Vec<_>>()
        .join(";")
}

fn export_variables(file: &Path) -> io::Result<()> {
    // Keep the real encryption gate in tests, replacing only the HKCU data.
    if cfg!(test) {
        return fs::write(file, b"[]");
    }
    let key = RegKey::predef(HKEY_CURRENT_USER).open_subkey("Environment")?;
    let mut vars = vec![];
    for pair in key.enum_values() {
        let (name, raw) = pair?;
        if matches!(raw.vtype, REG_SZ | REG_EXPAND_SZ) {
            let var = Variable {
                name,
                expand: raw.vtype == REG_EXPAND_SZ,
                value: String::from_reg_value(&raw)?,
            };
            if var.keep() {
                vars.push(var);
            }
        }
    }
    fs::write(file, serde_json::to_vec_pretty(&vars)?)
}

fn import_variable(var: &Variable) -> io::Result<()> {
    let (key, _) = RegKey::predef(HKEY_CURRENT_USER).create_subkey("Environment")?;
    let mut expand = var.expand;
    let path = var.name.eq_ignore_ascii_case("path");
    let old = match key.get_raw_value(&var.name) {
        Ok(raw) if path && matches!(raw.vtype, REG_SZ | REG_EXPAND_SZ) => {
            expand |= raw.vtype == REG_EXPAND_SZ;
            String::from_reg_value(&raw)?
        }
        Ok(_) => return Ok(()),
        Err(e) if e.kind() == io::ErrorKind::NotFound => String::new(),
        Err(e) => return Err(e),
    };
    let value = if path {
        merge_path(&old, &var.value)
    } else {
        var.value.clone()
    };
    if value == old {
        return Ok(());
    }
    let mut raw = value.to_reg_value();
    if expand {
        raw.vtype = REG_EXPAND_SZ;
    }
    key.set_raw_value(&var.name, &raw)
}

fn location(key: &str, tail: &str) -> io::Result<PathBuf> {
    std::env::var_os(key)
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .map(|p| p.join(tail))
        .ok_or(io::ErrorKind::NotFound.into())
}
fn hosts() -> io::Result<PathBuf> {
    location("SystemRoot", r"System32\drivers\etc\hosts")
}
fn fonts() -> io::Result<PathBuf> {
    location("LOCALAPPDATA", r"Microsoft\Windows\Fonts")
}
fn font_files(dir: &Path) -> io::Result<Vec<PathBuf>> {
    let mut files = vec![];
    if !dir.try_exists()? {
        return Ok(files);
    }
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        let p = entry.path();
        if entry.file_type()?.is_file()
            && matches!(
                p.extension()
                    .and_then(|e| e.to_str())
                    .unwrap_or("")
                    .to_ascii_lowercase()
                    .as_str(),
                "ttf" | "otf" | "ttc"
            )
        {
            files.push(p);
        }
    }
    Ok(files)
}
fn same_font_path(value: &str, dest: &Path) -> bool {
    value.trim_matches('"').replace('/', "\\").to_lowercase()
        == dest.to_string_lossy().replace('/', "\\").to_lowercase()
}

fn font_value_name(dest: &Path) -> String {
    let kind = match dest.extension().unwrap().to_ascii_lowercase().to_str() {
        Some("otf") => "OpenType",
        Some("ttc") => "TrueType Collection",
        _ => "TrueType",
    };
    format!("{} ({kind})", dest.file_stem().unwrap().to_string_lossy())
}

fn install_font(src: &Path) -> io::Result<()> {
    let dir = fonts()?;
    fs::create_dir_all(&dir)?;
    let dest = dir.join(src.file_name().unwrap());
    if !dest.try_exists()? {
        let mut input = fs::File::open(src)?;
        let mut output = fs::File::create_new(&dest)?;
        if let Err(e) = io::copy(&mut input, &mut output) {
            drop(output);
            let _ = fs::remove_file(&dest);
            return Err(e);
        }
    }
    if !dest.symlink_metadata()?.is_file() {
        return Err(io::ErrorKind::InvalidData.into());
    }
    let (key, _) = RegKey::predef(HKEY_CURRENT_USER)
        .create_subkey(r"SOFTWARE\Microsoft\Windows NT\CurrentVersion\Fonts")?;
    for entry in key.enum_values() {
        let (_, raw) = entry?;
        if matches!(raw.vtype, REG_SZ | REG_EXPAND_SZ) {
            let value = String::from_reg_value(&raw)?;
            let path = if raw.vtype == REG_EXPAND_SZ {
                sys::expand(&value)
            } else {
                value
            };
            if same_font_path(&path, &dest) {
                return Ok(());
            }
        }
    }
    let name = font_value_name(&dest);
    match key.get_raw_value(&name) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => key.set_value(name, &dest.as_os_str()),
        Err(e) => Err(e),
        Ok(_) => Ok(()),
    }
}

fn entries(text: &str) -> impl Iterator<Item = &str> {
    text.trim_start_matches('\u{feff}')
        .lines()
        .map(|l| l.split('#').next().unwrap().trim())
        .filter(|s| !s.is_empty())
}
fn has_custom_hosts_entries(text: &str) -> bool {
    entries(text).next().is_some()
}
fn missing_hosts(current: &str, saved: &str) -> Vec<String> {
    let norm = |s: &str| {
        s.split_whitespace()
            .collect::<Vec<_>>()
            .join(" ")
            .to_ascii_lowercase()
    };
    let mut seen: HashSet<_> = entries(current).map(norm).collect();
    entries(saved)
        .filter(|s| seen.insert(norm(s)))
        .map(str::to_owned)
        .collect()
}
// False means missing entries require elevation.
fn append_hosts(path: &Path, saved: &str, elevated: impl FnOnce() -> bool) -> io::Result<bool> {
    let bytes = fs::read(path)?;
    let lines = missing_hosts(&String::from_utf8_lossy(&bytes), saved);
    if lines.is_empty() {
        return Ok(true);
    }
    if !elevated() {
        return Ok(false);
    }
    fs::write(path.with_extension("rk-bak"), &bytes)?;
    let mut out = fs::OpenOptions::new().append(true).open(path)?;
    if !bytes.is_empty() && !bytes.ends_with(b"\n") {
        out.write_all(b"\r\n")?;
    }

    for line in lines {
        write!(out, "{}\r\n", line)?;
    }
    Ok(true)
}
fn backup_hosts(dest: &Path) -> io::Result<()> {
    let data = match fs::read(hosts()?) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => vec![],
        result => result?,
    };
    if has_custom_hosts_entries(&String::from_utf8_lossy(&data)) {
        fs::write(dest, data)
    } else if dest.try_exists()? {
        fs::remove_file(dest)
    } else {
        Ok(())
    }
}

fn backup_fonts(source: &Path, target: &Path) -> io::Result<()> {
    let files = font_files(source)?;
    if target.try_exists()? {
        use std::os::windows::fs::MetadataExt;
        if target.symlink_metadata()?.file_attributes() & 0x400 != 0 {
            return Err(io::ErrorKind::InvalidInput.into());
        }
    }
    let mut current = HashSet::new();
    for src in files {
        let name = src.file_name().unwrap();
        current.insert(name.to_string_lossy().to_lowercase());
        fs::create_dir_all(target)?;
        fs::copy(&src, target.join(name))?;
    }
    // Only prune known font files after successful enumeration and copy.
    for old in font_files(target)? {
        if !current.contains(&old.file_name().unwrap().to_string_lossy().to_lowercase()) {
            fs::remove_file(old)?;
        }
    }
    Ok(())
}

pub fn backup(dir: &Path, allowed: bool) -> bool {
    let mut ok = !allowed || export_variables(&dir.join("user-env.json")).is_ok();
    if !cfg!(test) {
        ok &= backup_hosts(&dir.join("hosts")).is_ok();
        ok &= fonts()
            .and_then(|p| backup_fonts(&p, &dir.join("fonts")))
            .is_ok();
    }
    ok
}

pub fn restore(dir: &Path, dry: bool, say: &impl Fn(String)) -> u64 {
    let dry = dry || cfg!(test);
    let mut errors = 0;
    let file = dir.join("user-env.json");
    if file.exists() {
        match fs::read(file).and_then(|b| Ok(serde_json::from_slice::<Vec<Variable>>(&b)?)) {
            Ok(mut vars) => {
                vars.retain(Variable::keep);
                say(tr!("env.vars", vars.len()));
                if !dry {
                    for var in vars {
                        errors += u64::from(import_variable(&var).is_err());
                    }
                }
            }
            Err(_) => errors += 1,
        }
    }
    match font_files(&dir.join("fonts")) {
        Ok(files) => {
            say(tr!("env.fonts", files.len()));
            if !dry {
                for src in files {
                    errors += u64::from(install_font(&src).is_err());
                }
            }
        }
        Err(_) => errors += 1,
    }
    let file = dir.join("hosts");
    if file.exists() {
        match fs::read(&file) {
            Ok(bytes) => {
                let saved = String::from_utf8_lossy(&bytes);
                say(tr!("env.hosts", entries(&saved).count()));
                if !dry && has_custom_hosts_entries(&saved) {
                    match hosts().and_then(|p| append_hosts(&p, &saved, sys::is_elevated)) {
                        Ok(true) => {}
                        Ok(false) => {
                            say(tr!("env.admin", file.display()));
                            errors += 1;
                        }
                        Err(_) => errors += 1,
                    }
                }
            }
            Err(_) => errors += 1,
        }
    }
    if errors > 0 {
        say(tr!("env.fail"));
    }
    errors
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn path_and_registry_filter() {
        assert_eq!(
            merge_path(r"C:\First;D:\bin\", r"d:\BIN;E:\new;E:\NEW\"),
            r"C:\First;D:\bin\;E:\new"
        );
        for (name, value, keep) in [
            ("temp", "x", false),
            ("Tmp", "x", false),
            ("OneDriveBusiness", "x", false),
            ("A", " ", false),
            ("Path", "%HOME%", true),
        ] {
            let v = Variable {
                name: name.into(),
                expand: true,
                value: value.into(),
            };
            let saved: Variable = serde_json::from_slice(&serde_json::to_vec(&v).unwrap()).unwrap();
            assert_eq!(saved.keep(), keep);
            assert!(saved.expand);
        }
    }
    #[test]
    fn dry_environment_inventory() {
        let _lock = crate::lang::test_lock();
        let tmp = crate::testkit::Tmp::new("dry-environment");
        let dir = tmp.join("inventory");
        crate::testkit::put(&dir.join("fonts/a.TTF"), "test");
        crate::testkit::put(&dir.join("fonts/b.otf"), "test");
        crate::testkit::put(&dir.join("fonts/c.ttc"), "test");
        crate::testkit::put(&dir.join("fonts/ignore.txt"), "test");
        crate::testkit::put(&dir.join("hosts"), "# test\n::1 example");
        crate::testkit::put(
            &dir.join("user-env.json"),
            r#"[{"name":"TEMP","expand":false,"value":"test"}]"#,
        );
        let lines = std::cell::RefCell::new(Vec::new());
        assert_eq!(restore(&dir, true, &|s| lines.borrow_mut().push(s)), 0);
        assert_eq!(
            lines.into_inner(),
            [tr!("env.vars", 0), tr!("env.fonts", 3), tr!("env.hosts", 1)]
        );
    }
    #[test]
    fn font_registration_and_cleanup() {
        assert!(same_font_path(
            r"C:\Fonts\ТЕСТ.ttf",
            Path::new(r"c:\fonts\тест.TTF")
        ));
        assert_ne!(
            font_value_name(Path::new("A.TTF")),
            font_value_name(Path::new("A.ttc"))
        );
        let tmp = crate::testkit::Tmp::new("font-sync");
        let source = tmp.join("source");
        let target = tmp.join("inventory/fonts");
        crate::testkit::put(&source.join("A.ttf"), "new");
        crate::testkit::put(&target.join("old.TTC"), "obsolete");
        crate::testkit::put(&target.join("keep.txt"), "unrelated");
        backup_fonts(&source, &target).unwrap();
        assert!(!target.join("old.TTC").exists());
        assert_eq!(fs::read(target.join("A.ttf")).unwrap(), b"new");
        fs::remove_file(source.join("A.ttf")).unwrap();
        backup_fonts(&source, &target).unwrap();
        assert!(font_files(&target).unwrap().is_empty());
        assert!(target.join("keep.txt").exists());
    }

    #[test]
    fn hosts_append_once() {
        assert!(!has_custom_hosts_entries("\u{feff} # example\r\n \n"));
        let saved = "127.0.0.1 LOCALHOST\n::1 example\n::1   Example # test";
        assert!(has_custom_hosts_entries(saved));
        let tmp = crate::testkit::Tmp::new("hosts");
        let path = tmp.join("hosts");
        let old = "# keep\n127.0.0.1\tlocalhost";
        fs::write(&path, old).unwrap();
        assert!(!append_hosts(&path, saved, || false).unwrap());
        assert!(!tmp.join("hosts.rk-bak").exists());
        assert_eq!(fs::read_to_string(&path).unwrap(), old);
        assert!(append_hosts(&path, saved, || true).unwrap());
        assert!(append_hosts(&path, saved, || panic!("already up to date")).unwrap());
        assert_eq!(
            fs::read_to_string(path).unwrap(),
            format!("{old}\r\n::1 example\r\n")
        );
        assert_eq!(fs::read_to_string(tmp.join("hosts.rk-bak")).unwrap(), old);
    }
}
