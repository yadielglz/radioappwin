use chrono::Local;
use std::collections::VecDeque;
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::PathBuf;
use std::sync::{Mutex, OnceLock};

use crate::data::default_app_data_folder;

const MAX_MEMORY_LINES: usize = 500;

static LOG_BUFFER: OnceLock<Mutex<VecDeque<String>>> = OnceLock::new();

fn buffer() -> &'static Mutex<VecDeque<String>> {
    LOG_BUFFER.get_or_init(|| Mutex::new(VecDeque::with_capacity(MAX_MEMORY_LINES)))
}

pub fn logs_folder() -> PathBuf {
    let dir = default_app_data_folder().join("logs");
    let _ = fs::create_dir_all(&dir);
    dir
}

pub fn log_info(category: &str, message: &str) {
    write_entry("INFO", category, message);
}

pub fn log_warn(category: &str, message: &str) {
    write_entry("WARN", category, message);
}

pub fn log_error(category: &str, message: &str) {
    write_entry("ERROR", category, message);
}

pub fn recent_logs() -> Vec<String> {
    buffer()
        .lock()
        .map(|g| g.iter().cloned().collect())
        .unwrap_or_default()
}

fn write_entry(level: &str, category: &str, message: &str) {
    let now = Local::now();
    let line = format!(
        "[{}] [{}] [{}] {}",
        now.format("%Y-%m-%d %H:%M:%S"),
        level,
        category,
        message
    );
    if let Ok(mut g) = buffer().lock() {
        if g.len() >= MAX_MEMORY_LINES {
            g.pop_front();
        }
        g.push_back(line.clone());
    }
    let file_path = logs_folder().join(format!("radioapp-{}.log", now.format("%Y-%m-%d")));
    if let Ok(mut f) = OpenOptions::new().create(true).append(true).open(file_path) {
        let _ = writeln!(f, "{line}");
    }
}
