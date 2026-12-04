//! Messages from a working thread to whoever shows them (the window, or the console in headless mode).
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::Sender;
use std::sync::Arc;

pub enum Msg {
    Line(String),
    Progress(usize, usize, String),
    /// Bytes copied so far and bytes planned for the whole job (total 0 = not known yet).
    /// Sent by update/restore from the core branch; the window already shows it.
    #[allow(dead_code)]
    Bytes(u64, u64),
    Status(String),
    Scan(Box<crate::scan::ScanResult>),
    Toast(String, String),
    Done(i32),
}

#[derive(Clone)]
pub struct Out {
    tx: Sender<Msg>,
    ctx: Option<eframe::egui::Context>,
    stop: Arc<AtomicBool>,
}

impl Out {
    pub fn new(tx: Sender<Msg>, ctx: Option<eframe::egui::Context>) -> Self {
        Out { tx, ctx, stop: Arc::new(AtomicBool::new(false)) }
    }
    pub fn send(&self, m: Msg) {
        let _ = self.tx.send(m);
        if let Some(c) = &self.ctx {
            c.request_repaint();
        }
    }
    pub fn line(&self, s: impl Into<String>) {
        self.send(Msg::Line(s.into()));
    }
    pub fn progress(&self, i: usize, n: usize, label: &str) {
        self.send(Msg::Progress(i, n, label.to_string()));
    }
    #[allow(dead_code)] // called by update/restore from the core branch
    pub fn bytes(&self, done: u64, total: u64) {
        self.send(Msg::Bytes(done, total));
    }
    pub fn status(&self, s: impl Into<String>) {
        self.send(Msg::Status(s.into()));
    }
    /// The flag the window sets to ask the job to stop.
    pub fn stop_flag(&self) -> Arc<AtomicBool> {
        self.stop.clone()
    }
    /// Checked by the job between files; a stopped job finishes the current file and ends with code 4.
    #[allow(dead_code)] // checked by update/restore from the core branch
    pub fn stopped(&self) -> bool {
        self.stop.load(Ordering::Relaxed)
    }
}
