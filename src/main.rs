//! Reinstall Kit - a backup kit for reinstalling Windows.
//! One program, no console window: the window (ui.rs) plus a few headless modes used by
//! Task Scheduler, the installer and tests.
#![windows_subsystem = "windows"]

mod check;
mod disk;
#[cfg(test)]
mod e2e;
mod lang;
mod out;
mod restore;
mod scan;
mod settings;
mod sync;
mod sys;
mod environment;
#[cfg(test)]
mod testkit;
mod ui;
mod update;

use out::{Msg, Out};
use settings::Settings;
use std::io::Write;
use std::sync::mpsc::channel;

/// Runs a job without a window and returns its exit code. Its lines go to standard output as they come
/// (visible when the output is redirected to a file or a pipe); the other messages (notifications) are returned.
fn headless(job: impl FnOnce(Out) -> i32 + Send) -> (i32, Vec<Msg>) {
    let (tx, rx) = channel();
    let out = Out::new(tx, None);
    sys::stop_on_ctrl_c(out.stop_flag());
    std::thread::scope(|s| {
        let h = s.spawn(move || job(out));
        let mut o = std::io::stdout();
        let mut rest = vec![];
        let mut last = std::time::Instant::now();
        for m in rx {
            match m {
                Msg::Line(l) => {
                    let _ = writeln!(o, "{}", l);
                }
                // a long copy says now and then how far it is, so a log file shows it was alive
                Msg::Bytes(done, total) => {
                    if total > 0 && last.elapsed().as_secs() >= 30 {
                        last = std::time::Instant::now();
                        let _ = writeln!(o, "  ... {} / {}", lang::fmt_size(done), lang::fmt_size(total));
                    }
                }
                Msg::Progress(..) | Msg::Status(_) | Msg::Done(_) => {}
                other => rest.push(other),
            }
        }
        (h.join().unwrap_or(1), rest)
    })
}

/// Arguments the window itself understands.
const WINDOW_ARGS: [&str; 3] = ["--page", "--selftest", "--safe-gfx"];

/// An option this program does not know (the commands themselves are matched before this is asked).
fn unknown_option(a: &str) -> bool {
    a.starts_with("--") && !WINDOW_ARGS.contains(&a)
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let s = Settings::load(&settings::settings_path());
    lang::init(s.as_ref().map(|s| s.language.as_str()).unwrap_or("auto"));
    let arg = |i: usize| args.get(i).cloned().unwrap_or_default();

    let code = match arg(0).as_str() {
        // From Task Scheduler: no window at all, low priority, a notification when the copy is made.
        "--auto" => {
            sys::low_priority_process();
            sys::set_process_limit(2);
            let (code, msgs) = headless(|o| update::run(false, true, o));
            for m in msgs {
                if let Msg::Toast(title, text) = m {
                    sys::balloon(&title, &text);
                }
            }
            code
        }
        // Used by the installer and by "Save settings". Without readable settings nothing is scheduled.
        "--schedule" => match Settings::load_checked(&settings::settings_path()) {
            Ok(Some(s)) => {
                if s.schedule.enabled {
                    match sys::schedule_daily(&s.schedule.time) {
                        Ok(()) => 0,
                        Err(e) => {
                            let _ = writeln!(std::io::stdout(), "{}", tr!("sched.err", e));
                            1
                        }
                    }
                } else {
                    sys::unschedule();
                    0
                }
            }
            Ok(None) => {
                let _ = writeln!(std::io::stdout(), "{}", tr!("upd.notconfigured"));
                2
            }
            Err(e) => {
                let _ = writeln!(std::io::stdout(), "{}", tr!("upd.badsettings", e));
                2
            }
        },
        "--unschedule" => {
            sys::unschedule();
            0
        }
        // Marks the disk for copies: `ReinstallKit.exe --mark G:\Backups`. Only on the user's own command.
        "--mark" => {
            let place = arg(1);
            if sys::root_of(&place).is_none() {
                let _ = writeln!(std::io::stdout(), "{}", tr!("wiz.err.badpath", place));
                2
            } else if !std::path::Path::new(&place).is_dir() {
                // A typo must not create a folder that then looks like a disk for copies.
                let _ = writeln!(std::io::stdout(), "{}", tr!("mark.nofolder", place));
                2
            } else {
                match disk::mark(&place) {
                    Ok(()) => {
                        let _ = writeln!(std::io::stdout(), "{}", tr!("mark.done", place));
                        0
                    }
                    Err(e) => {
                        let _ = writeln!(std::io::stdout(), "{}", tr!("wiz.err.mark", place, e));
                        1
                    }
                }
            }
        }
        "--toast" => {
            let a = arg(1);
            let (t, x) = a.split_once('|').unwrap_or((a.as_str(), ""));
            sys::balloon(t, x);
            0
        }
        // Headless runs for tests and for those who prefer a command line.
        "--update" | "--update-dry" => {
            let (code, _) = headless(|o| update::run(arg(0) == "--update-dry", false, o));
            code
        }
        "--check" => {
            let (code, _) = headless(check::run);
            code
        }
        "--restore-dry" => {
            let steps = restore::STEPS.iter().take(9).map(|s| s.to_string()).collect();
            let (code, _) = headless(|o| restore::run(arg(1), true, steps, o));
            code
        }
        "--scan" => {
            let (tx, _rx) = channel();
            // Broken settings: still scan (as with none), but say so on stderr, where it does not spoil the JSON.
            let broken = Settings::load_checked(&settings::settings_path()).err();
            if let Some(e) = &broken {
                let _ = writeln!(std::io::stderr(), "{}", tr!("upd.badsettings", e));
            }
            let r = scan::scan(s.as_ref(), &Out::new(tx, None));
            let _ = writeln!(std::io::stdout(), "{}", serde_json::to_string_pretty(&r).unwrap_or_default());
            if broken.is_some() {
                1
            } else {
                0
            }
        }
        // The window takes only these; anything else starting with "--" is a mistyped command, not a reason
        // to open a window (a script that calls the program must get an answer and an exit code).
        a if unknown_option(a) => {
            let _ = writeln!(std::io::stdout(), "{}", tr!("arg.unknown", a));
            2
        }
        _ => {
            ui::run(args);
            0
        }
    };
    std::process::exit(code);
}

#[cfg(test)]
mod tests {
    use super::*;

    // The headless runner hands back the exit code and the messages that are not plain lines (notifications).
    #[test]
    fn headless_returns_the_code_and_the_notifications() {
        let (code, rest) = headless(|o| {
            o.line("a line goes to the console");
            o.bytes(1, 2);
            o.progress(1, 1, "x");
            o.status("y");
            o.send(Msg::Toast("title".into(), "text".into()));
            o.send(Msg::Done(7));
            7
        });
        assert_eq!(code, 7);
        assert_eq!(rest.len(), 1);
        assert!(matches!(&rest[0], Msg::Toast(t, x) if t == "title" && x == "text"));
    }

    // A mistyped command (say --version) answers with exit code 2 instead of opening a window.
    #[test]
    fn only_window_options_open_a_window() {
        for a in ["--version", "--help", "--updte", "--"] {
            assert!(unknown_option(a), "{a}");
        }
        for a in ["", "--page", "--selftest", "--safe-gfx", "setup"] {
            assert!(!unknown_option(a), "{a}");
        }
    }
}
