use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{LazyLock, Mutex};

use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Manager};

pub(crate) const LOG_DIRECTORY: &str = "logs";
const LOG_PREFIX: &str = "sh2nlog_";
const LOG_EXTENSION: &str = ".log";
const LOG_RETENTION_DAYS: i64 = 30;
const MAX_DIAGNOSTIC_LOG_FILES: usize = 20;
static LOG_FILE_LOCK: LazyLock<Mutex<()>> = LazyLock::new(|| Mutex::new(()));
static SESSION_LOG_PATH: LazyLock<Mutex<Option<PathBuf>>> = LazyLock::new(|| Mutex::new(None));

pub(crate) struct DiagnosticLogSnapshot {
    pub(crate) entries: Vec<LogEntry>,
    pub(crate) files: Vec<(String, Vec<u8>)>,
}

pub(crate) fn install_panic_hook(app: &AppHandle) {
    let app = app.clone();
    let previous = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let payload = info
            .payload()
            .downcast_ref::<&str>()
            .copied()
            .or_else(|| info.payload().downcast_ref::<String>().map(String::as_str))
            .unwrap_or("panic payload unavailable");
        let location = info
            .location()
            .map(|location| format!(" [{}:{}]", location.file(), location.line()))
            .unwrap_or_default();
        let _ = append_event(
            &app,
            LogEvent {
                level: "error".into(),
                operation: "rust.panic".into(),
                message: format!("{payload}{location}"),
                request_id: None,
                details: None,
            },
        );
        previous(info);
    }));
}

pub(crate) fn record_startup_event(app: &AppHandle, message: &str) {
    let _ = append_event(
        app,
        LogEvent {
            level: "info".into(),
            operation: "app.startup".into(),
            message: message.into(),
            request_id: None,
            details: None,
        },
    );
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct LogEvent {
    pub(crate) level: String,
    pub(crate) operation: String,
    pub(crate) message: String,
    pub(crate) request_id: Option<String>,
    pub(crate) details: Option<serde_json::Value>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct LogEntry {
    pub(crate) timestamp: String,
    pub(crate) level: String,
    pub(crate) operation: String,
    pub(crate) message: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) request_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) details: Option<serde_json::Value>,
}

pub(crate) fn append_event(app: &AppHandle, event: LogEvent) -> Result<(), String> {
    let entry = LogEntry {
        timestamp: timestamp(),
        level: normalize_level(&event.level),
        operation: limit_text(event.operation.trim(), 256),
        message: limit_text(&event.message.replace(['\r', '\n'], " "), 4096),
        request_id: event.request_id.map(|value| limit_text(value.trim(), 128)),
        details: event.details,
    };
    let _guard = LOG_FILE_LOCK.lock().map_err(|error| error.to_string())?;
    let directory = log_directory(app)?;
    let path = session_log_path(&directory)?;
    append_entry_unlocked(&path, entry)
}

pub(crate) fn clear_logs(app: &AppHandle) -> Result<(), String> {
    let _guard = LOG_FILE_LOCK.lock().map_err(|error| error.to_string())?;
    let directory = log_directory(app)?;
    clear_logs_in_dir(&directory)
}

pub(crate) fn diagnostic_log_snapshot(app: &AppHandle, max_entries: usize) -> Result<DiagnosticLogSnapshot, String> {
    let _guard = LOG_FILE_LOCK.lock().map_err(|error| error.to_string())?;
    let directory = log_directory(app)?;
    collect_diagnostic_snapshot(&directory, max_entries)
}

fn session_log_path(directory: &Path) -> Result<PathBuf, String> {
    let mut cached = SESSION_LOG_PATH.lock().map_err(|error| error.to_string())?;
    if let Some(path) = cached.as_ref() {
        return Ok(path.clone());
    }
    let date = local_date_string();
    let path = create_next_session_log_file(directory, &date)?;
    *cached = Some(path.clone());
    Ok(path)
}

fn create_next_session_log_file(directory: &Path, date: &str) -> Result<PathBuf, String> {
    fs::create_dir_all(directory).map_err(|error| error.to_string())?;
    prune_expired_logs(directory, date);
    let mut next_index = max_launch_index_for_date(directory, date)?.saturating_add(1);
    loop {
        let filename = format!("{LOG_PREFIX}{date}_{next_index}{LOG_EXTENSION}");
        let candidate = directory.join(&filename);
        match OpenOptions::new().write(true).create_new(true).open(&candidate) {
            Ok(_) => return Ok(candidate),
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {
                next_index = next_index.saturating_add(1);
            }
            Err(error) => return Err(error.to_string()),
        }
    }
}

fn max_launch_index_for_date(directory: &Path, date: &str) -> Result<u32, String> {
    if !directory.exists() {
        return Ok(0);
    }
    let mut max_index = 0u32;
    for entry in fs::read_dir(directory).map_err(|error| error.to_string())? {
        let entry = entry.map_err(|error| error.to_string())?;
        let name = entry.file_name();
        let Some(file_name) = name.to_str() else {
            continue;
        };
        if let Some((file_date, index)) = parse_session_log_filename(file_name) {
            if file_date == date {
                max_index = max_index.max(index);
            }
        }
    }
    Ok(max_index)
}

fn parse_session_log_filename(file_name: &str) -> Option<(&str, u32)> {
    let stem = file_name
        .strip_prefix(LOG_PREFIX)?
        .strip_suffix(LOG_EXTENSION)?;
    let (date, index_str) = stem.split_once('_')?;
    if !is_valid_date_prefix(date) {
        return None;
    }
    let index = index_str.parse::<u32>().ok()?;
    if index == 0 {
        return None;
    }
    Some((date, index))
}

fn is_valid_date_prefix(date: &str) -> bool {
    let bytes = date.as_bytes();
    bytes.len() == 10
        && bytes[4] == b'-'
        && bytes[7] == b'-'
        && bytes
            .iter()
            .enumerate()
            .all(|(i, b)| i == 4 || i == 7 || b.is_ascii_digit())
}

fn is_log_file_name(file_name: &str) -> bool {
    file_name.ends_with(LOG_EXTENSION) || file_name.starts_with("app.log")
}

fn prune_expired_logs(directory: &Path, current_date: &str) {
    let Ok(today) = chrono::NaiveDate::parse_from_str(current_date, "%Y-%m-%d") else {
        return;
    };
    let Some(cutoff) = today.checked_sub_days(chrono::Days::new(LOG_RETENTION_DAYS as u64)) else {
        return;
    };
    let Ok(entries) = fs::read_dir(directory) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if !path.is_file() {
            continue;
        }
        let Some(file_name) = path.file_name().and_then(|name| name.to_str()) else {
            continue;
        };
        let Some((file_date_str, _)) = parse_session_log_filename(file_name) else {
            continue;
        };
        if let Ok(file_date) = chrono::NaiveDate::parse_from_str(file_date_str, "%Y-%m-%d") {
            if file_date < cutoff {
                let _ = fs::remove_file(path);
            }
        }
    }
}

fn clear_logs_in_dir(directory: &Path) -> Result<(), String> {
    if !directory.exists() {
        return Ok(());
    }
    for entry in fs::read_dir(directory).map_err(|error| error.to_string())? {
        let entry = entry.map_err(|error| error.to_string())?;
        let path = entry.path();
        if !path.is_file() {
            continue;
        }
        let Some(file_name) = path.file_name().and_then(|name| name.to_str()) else {
            continue;
        };
        if is_log_file_name(file_name) {
            fs::remove_file(path).map_err(|error| error.to_string())?;
        }
    }
    Ok(())
}

fn collect_diagnostic_snapshot(directory: &Path, max_entries: usize) -> Result<DiagnosticLogSnapshot, String> {
    if !directory.exists() {
        return Ok(DiagnosticLogSnapshot {
            entries: Vec::new(),
            files: Vec::new(),
        });
    }

    let mut dated_files: Vec<(String, u32, PathBuf, String)> = Vec::new();
    let mut legacy_files: Vec<(u8, PathBuf, String)> = Vec::new();

    for entry in fs::read_dir(directory).map_err(|error| error.to_string())? {
        let entry = entry.map_err(|error| error.to_string())?;
        let path = entry.path();
        if !path.is_file() {
            continue;
        }
        let Some(file_name) = path.file_name().and_then(|name| name.to_str()).map(str::to_owned) else {
            continue;
        };
        if let Some((date, index)) = parse_session_log_filename(&file_name) {
            dated_files.push((date.to_owned(), index, path, file_name));
        } else if let Some(order) = legacy_log_order(&file_name) {
            legacy_files.push((order, path, file_name));
        }
    }

    legacy_files.sort_by_key(|(order, _, _)| *order);
    dated_files.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.cmp(&b.1)));

    let mut ordered_paths: Vec<(PathBuf, String)> = legacy_files
        .into_iter()
        .map(|(_, path, name)| (path, name))
        .chain(dated_files.into_iter().map(|(_, _, path, name)| (path, name)))
        .collect();

    if ordered_paths.len() > MAX_DIAGNOSTIC_LOG_FILES {
        let start = ordered_paths.len() - MAX_DIAGNOSTIC_LOG_FILES;
        ordered_paths.drain(..start);
    }

    let mut entries = Vec::new();
    let mut files = Vec::new();
    for (path, file_name) in ordered_paths {
        let contents = fs::read(&path).map_err(|error| error.to_string())?;
        for line in String::from_utf8_lossy(&contents).lines() {
            if let Ok(entry) = serde_json::from_str::<LogEntry>(line) {
                if matches!(entry.level.as_str(), "WARN" | "ERROR") {
                    entries.push(entry);
                }
            }
        }
        files.push((format!("{LOG_DIRECTORY}/{file_name}"), contents));
    }

    if entries.len() > max_entries {
        let start = entries.len() - max_entries;
        entries.drain(..start);
    }

    Ok(DiagnosticLogSnapshot { entries, files })
}

fn legacy_log_order(file_name: &str) -> Option<u8> {
    match file_name {
        "app.log.2" => Some(0),
        "app.log.1" => Some(1),
        "app.log" => Some(2),
        _ => None,
    }
}

fn append_entry_unlocked(path: &Path, entry: LogEntry) -> Result<(), String> {
    let line = serde_json::to_string(&entry).map_err(|error| error.to_string())? + "\n";
    let directory = path.parent().ok_or("日志路径没有父目录")?;
    fs::create_dir_all(directory).map_err(|error| error.to_string())?;
    let mut file = OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)
        .map_err(|error| error.to_string())?;
    file.write_all(line.as_bytes()).map_err(|error| error.to_string())?;
    file.flush().map_err(|error| error.to_string())
}

fn log_directory(app: &AppHandle) -> Result<PathBuf, String> {
    app.path()
        .app_data_dir()
        .map(|directory| directory.join(LOG_DIRECTORY))
        .map_err(|error| error.to_string())
}

fn local_date_string() -> String {
    chrono::Local::now().format("%Y-%m-%d").to_string()
}

fn timestamp() -> String {
    chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true)
}

fn normalize_level(level: &str) -> String {
    match level.to_ascii_uppercase().as_str() {
        "DEBUG" => "DEBUG".into(),
        "WARN" | "WARNING" => "WARN".into(),
        "ERROR" => "ERROR".into(),
        _ => "INFO".into(),
    }
}

fn limit_text(value: &str, max: usize) -> String {
    value.chars().take(max).collect()
}

#[cfg(test)]
mod tests {
    use super::{
        append_entry_unlocked, clear_logs_in_dir, collect_diagnostic_snapshot,
        create_next_session_log_file, normalize_level, parse_session_log_filename, LogEntry,
        LOG_FILE_LOCK,
    };
    use std::fs;
    use std::path::{Path, PathBuf};
    use std::time::{SystemTime, UNIX_EPOCH};

    #[test]
    fn levels_normalize() {
        assert_eq!(normalize_level("trace"), "INFO");
        assert_eq!(normalize_level("warning"), "WARN");
    }

    #[test]
    fn parses_date_and_launch_index() {
        assert_eq!(parse_session_log_filename("sh2nlog_2026-12-08_1.log"), Some(("2026-12-08", 1)));
        assert_eq!(parse_session_log_filename("sh2nlog_2026-12-08_12.log"), Some(("2026-12-08", 12)));
        assert_eq!(parse_session_log_filename("sh2nlog_2026-12-08_0.log"), None);
        assert_eq!(parse_session_log_filename("2026-12-08_1.log"), None);
        assert_eq!(parse_session_log_filename("app.log"), None);
        assert_eq!(parse_session_log_filename("sh2nlog_2026-12-08.log"), None);
    }

    #[test]
    fn session_log_files_increment_per_date() {
        let directory = TempDirectory::new();
        let dir = directory.path();

        let first = create_next_session_log_file(dir, "2026-12-08").unwrap();
        let second = create_next_session_log_file(dir, "2026-12-08").unwrap();
        let next_day = create_next_session_log_file(dir, "2026-12-09").unwrap();

        assert_eq!(first.file_name().unwrap(), "sh2nlog_2026-12-08_1.log");
        assert_eq!(second.file_name().unwrap(), "sh2nlog_2026-12-08_2.log");
        assert_eq!(next_day.file_name().unwrap(), "sh2nlog_2026-12-09_1.log");
    }

    #[test]
    fn prunes_logs_older_than_30_days() {
        let directory = TempDirectory::new();
        let dir = directory.path();

        let expired = dir.join("sh2nlog_2026-11-07_1.log");
        let boundary = dir.join("sh2nlog_2026-11-08_1.log");
        let recent = dir.join("sh2nlog_2026-12-07_1.log");
        fs::write(&expired, b"expired").unwrap();
        fs::write(&boundary, b"boundary").unwrap();
        fs::write(&recent, b"recent").unwrap();

        let current = create_next_session_log_file(dir, "2026-12-08").unwrap();
        assert_eq!(current.file_name().unwrap(), "sh2nlog_2026-12-08_1.log");
        assert!(!expired.exists());
        assert!(boundary.exists());
        assert!(recent.exists());
    }

    #[test]
    fn snapshot_orders_dated_logs_chronologically_and_clears() {
        let directory = TempDirectory::new();
        let dir = directory.path();

        let f10 = create_next_session_log_file(dir, "2026-12-08").unwrap();
        fs::write(dir.join("sh2nlog_2026-12-08_10.log"), "{\"timestamp\":\"t10\",\"level\":\"WARN\",\"operation\":\"op\",\"message\":\"m10\"}\n").unwrap();
        fs::write(&f10, "{\"timestamp\":\"t1\",\"level\":\"ERROR\",\"operation\":\"op\",\"message\":\"m1\"}\n").unwrap();

        let snapshot = collect_diagnostic_snapshot(dir, 10).unwrap();
        let names: Vec<_> = snapshot.files.iter().map(|(name, _)| name.as_str()).collect();
        assert_eq!(names, vec!["logs/sh2nlog_2026-12-08_1.log", "logs/sh2nlog_2026-12-08_10.log"]);
        assert_eq!(snapshot.entries.len(), 2);
        assert_eq!(snapshot.entries[0].message, "m1");
        assert_eq!(snapshot.entries[1].message, "m10");

        clear_logs_in_dir(dir).unwrap();
        assert!(!dir.join("sh2nlog_2026-12-08_1.log").exists());
        assert!(!dir.join("sh2nlog_2026-12-08_10.log").exists());
    }

    #[test]
    fn concurrent_appends_preserve_entries() {
        let directory = TempDirectory::new();
        let path = directory.path().join("sh2nlog_2026-12-08_1.log");
        let workers: Vec<_> = (0..16)
            .map(|index| {
                let path = path.clone();
                std::thread::spawn(move || {
                    let _guard = LOG_FILE_LOCK.lock().unwrap();
                    append_entry_unlocked(
                        &path,
                        LogEntry {
                            timestamp: index.to_string(),
                            level: "INFO".into(),
                            operation: "logger.test".into(),
                            message: format!("entry-{index}"),
                            request_id: None,
                            details: None,
                        },
                    )
                })
            })
            .collect();
        for worker in workers {
            worker.join().unwrap().unwrap();
        }
        assert_eq!(fs::read_to_string(&path).unwrap().lines().count(), 16);
    }

    struct TempDirectory(PathBuf);

    impl TempDirectory {
        fn new() -> Self {
            let nanos = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos();
            let directory = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("target")
                .join("test-tmp")
                .join(format!("logger-{nanos}"));
            fs::create_dir_all(&directory).unwrap();
            Self(directory)
        }

        fn path(&self) -> &Path {
            &self.0
        }
    }

    impl Drop for TempDirectory {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }
}
