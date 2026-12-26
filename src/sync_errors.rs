//! A log of the times Music Library failed to pick up a rating or Love change,
//! kept in `%LOCALAPPDATA%\aurora_ng\sync-errors.jsonl`, one JSON object per
//! line. The message in the now-playing bar is gone by the time someone
//! wonders why a rating is missing from the catalog.

use std::{
    fs, io,
    path::{Path, PathBuf},
};

/// The oldest half is dropped when the log grows past this.
const MAX_BYTES: usize = 256 * 1024;

pub fn default_path() -> Option<PathBuf> {
    Some(crate::settings::data_dir()?.join("sync-errors.jsonl"))
}

pub fn append(log: &Path, file: &Path, error: &str, temporary: bool, at_ms: i64) -> io::Result<()> {
    let mut text = match fs::read(log) {
        Ok(bytes) => String::from_utf8_lossy(&bytes).into_owned(),
        Err(error) if error.kind() == io::ErrorKind::NotFound => String::new(),
        Err(error) => return Err(error),
    };
    let entry = serde_json::json!({
        "at_ms": at_ms,
        "path": file.to_string_lossy(),
        "error": error,
        "temporary": temporary,
    });
    text.push_str(&format!("{entry}\n"));
    if text.len() > MAX_BYTES {
        let lines: Vec<&str> = text.lines().collect();
        text = lines[lines.len() / 2..].join("\n") + "\n";
    }
    if let Some(folder) = log.parent() {
        fs::create_dir_all(folder)?;
    }
    fs::write(log, text)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_the_newest_errors() {
        let dir = tempfile::tempdir().unwrap();
        let log = dir.path().join("logs").join("sync-errors.jsonl");
        let file = Path::new(r"D:\MUSIC\Åge\12.mp3");
        append(&log, file, "busy", true, 1).unwrap();
        let first: serde_json::Value =
            serde_json::from_str(&fs::read_to_string(&log).unwrap()).unwrap();
        assert_eq!(first["path"], r"D:\MUSIC\Åge\12.mp3");
        assert_eq!(first["temporary"], true);

        let long = "x".repeat(MAX_BYTES / 4);
        for at_ms in 2..12 {
            append(&log, file, &long, false, at_ms).unwrap();
        }
        let text = fs::read_to_string(&log).unwrap();
        assert!(text.len() <= MAX_BYTES);
        let last: serde_json::Value = serde_json::from_str(text.lines().last().unwrap()).unwrap();
        assert_eq!(last["at_ms"], 11);
    }
}
