//! Manual program release check. Only the version is taken from the response.
use eframe::egui;
use std::sync::mpsc::{channel, Receiver, TryRecvError};

pub(super) const PAGE: &str = "https://github.com/ValenokMC/reinstall-kit/releases/latest";
pub(super) const INSTALLER: &str = "https://github.com/ValenokMC/reinstall-kit/releases/latest/download/ReinstallKit-setup.exe";

pub(super) enum Release {
    Idle,
    Checking(Receiver<Release>),
    UpToDate,
    Available(String),
    Error,
}

impl Release {
    pub(super) fn start(ctx: egui::Context) -> Self {
        let (tx, rx) = channel();
        match std::thread::Builder::new().spawn(move || {
            let _ = tx.send(fetch().unwrap_or(Self::Error));
            ctx.request_repaint();
        }) {
            Ok(_) => Self::Checking(rx),
            Err(_) => Self::Error,
        }
    }

    pub(super) fn poll(&mut self) {
        if let Self::Checking(rx) = self {
            *self = match rx.try_recv() {
                Ok(result) => result,
                Err(TryRecvError::Empty) => return,
                Err(TryRecvError::Disconnected) => Self::Error,
            };
        }
    }
}

fn fetch() -> Option<Release> {
    let curl = std::path::PathBuf::from(std::env::var_os("SystemRoot")?).join(r"System32\curl.exe");
    // sys::run uses CREATE_NO_WINDOW. Ignore personal curl configuration.
    let (code, body) = crate::sys::run(curl.to_str()?, &[
        "--disable", "--silent", "--show-error", "--fail", "--location", "--max-time", "8",
        "--header", "Accept: application/vnd.github+json",
        "--header", concat!("User-Agent: ReinstallKit/", env!("CARGO_PKG_VERSION")),
        "https://api.github.com/repos/ValenokMC/reinstall-kit/releases/latest",
    ])?;
    if code != 0 {
        return None;
    }
    parse_release(&body, env!("CARGO_PKG_VERSION"))
}

fn version(tag: &str) -> Option<[u64; 3]> {
    let mut parts = tag.strip_prefix('v').unwrap_or(tag).split('.');
    let mut numbers = [0; 3];
    for number in &mut numbers {
        let part = parts.next()?;
        if (part.len() > 1 && part.starts_with('0')) || !part.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        *number = part.parse().ok()?;
    }
    parts.next().is_none().then_some(numbers)
}

fn parse_release(body: &str, installed: &str) -> Option<Release> {
    #[derive(serde::Deserialize)]
    struct Latest {
        tag_name: String,
    }
    let latest: Latest = serde_json::from_str(body).ok()?;
    let tag = latest.tag_name;
    Some(if version(&tag)? > version(installed)? {
        Release::Available(tag.trim_start_matches('v').to_owned())
    } else {
        Release::UpToDate
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stable_versions_compare_numerically() {
        let check = |tag: &str, local| parse_release(&serde_json::json!({"tag_name": tag}).to_string(), local);
        assert!(matches!(check("v1.3.0", "1.3.0"), Some(Release::UpToDate)));
        assert!(matches!(check("v1.3.0", "2.0.0"), Some(Release::UpToDate)));
        assert!(matches!(check("v1.3.1", "1.3.0"), Some(Release::Available(v)) if v == "1.3.1"));
        assert!(matches!(check("v1.10.0", "v1.9.0"), Some(Release::Available(_))));
    }

    #[test]
    fn rejects_malformed_or_unstable_releases() {
        for tag in ["", "v", "vv1.2.3", "1.2", "1.2.3.4", "1..3", "1.02.3", "1.2.+3", "v1.2.3-beta", "latest"] {
            assert!(version(tag).is_none(), "{tag}");
        }
        for body in ["invalid", "{}", r#"{"tag_name":123}"#] {
            assert!(parse_release(body, "1.3.0").is_none());
        }
    }
}
