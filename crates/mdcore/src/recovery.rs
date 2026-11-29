//! Crash recovery: periodic snapshots of unsaved work.
//!
//! While the document has unsaved changes, the editor writes a snapshot at
//! most every [`INTERVAL`] seconds into its recovery folder (mdpad and
//! mdperfect each use their own). A clean save, a new or opened document,
//! or a normal exit removes it. Every running editor holds an OS lock on its
//! own `<id>.lock` file, so at start-up a snapshot whose lock nobody holds
//! belongs to a session that crashed (or was killed) — and another open
//! window is never mistaken for one.

use std::fs::{self, File, OpenOptions};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use crate::editor::{Editor, Eol};

/// Seconds between snapshots while there are unsaved changes.
pub const INTERVAL: f64 = 30.0;

/// Unsaved work left behind by a session that ended abnormally.
#[derive(Debug, Clone, PartialEq)]
pub struct Snapshot {
    /// Session id (file stem in the recovery folder).
    pub id: String,
    /// The document's file path, `None` for an untitled document.
    pub path: Option<PathBuf>,
    /// The line ends of the next save.
    pub eol: Eol,
    /// Snapshot time, seconds since the Unix epoch.
    pub saved_at: u64,
    /// Document text (LF line endings).
    pub text: String,
}

impl Snapshot {
    /// File name for prompts ("Untitled" without a path).
    pub fn name(&self) -> String {
        self.path
            .as_ref()
            .and_then(|p| p.file_name())
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| "Untitled".into())
    }

    /// How long ago the snapshot was written, in words.
    pub fn age(&self) -> String {
        let secs = unix_now().saturating_sub(self.saved_at);
        match secs {
            0..=89 => "less than a minute ago".into(),
            90..=5399 => format!("{} minutes ago", (secs + 30) / 60),
            5400..=129_599 => format!("{} hours ago", (secs + 1800) / 3600),
            _ => format!("{} days ago", (secs + 43_200) / 86_400),
        }
    }
}

fn unix_now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

/// Writes `data` to `path` atomically (temporary file, then rename).
fn write_atomic(path: &Path, data: &[u8]) -> std::io::Result<()> {
    let tmp = path.with_extension("tmp");
    fs::write(&tmp, data)?;
    fs::rename(&tmp, path)
}

/// This session's snapshot writer.
pub struct Recovery {
    dir: Option<PathBuf>,
    id: String,
    lock: Option<File>,
    last_version: u64,
    last_write: f64,
    written: bool,
}

impl Recovery {
    /// Starts recovery in `dir` (created when missing). Without a usable
    /// directory recovery is off and every call is a no-op.
    pub fn new(dir: Option<PathBuf>) -> Self {
        // pid + start time + a per-process counter: unique even when one
        // process creates several sessions in the same millisecond
        static NEXT: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
        let id = format!(
            "{}-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map(|d| d.as_millis())
                .unwrap_or(0),
            NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
        );
        let dir = dir.filter(|d| fs::create_dir_all(d).is_ok());
        let lock = dir.as_ref().and_then(|d| {
            let f = File::create(d.join(format!("{id}.lock"))).ok()?;
            f.try_lock().ok()?;
            Some(f)
        });
        Recovery {
            // without our own lock other instances could take our files
            dir: if lock.is_some() { dir } else { None },
            id,
            lock,
            last_version: u64::MAX,
            last_write: f64::NEG_INFINITY,
            written: false,
        }
    }

    fn file(&self, id: &str, ext: &str) -> Option<PathBuf> {
        self.dir.as_ref().map(|d| d.join(format!("{id}.{ext}")))
    }

    /// Snapshots of sessions that ended without cleaning up, newest first.
    pub fn find_orphans(&self) -> Vec<Snapshot> {
        let Some(dir) = &self.dir else {
            return Vec::new();
        };
        let Ok(entries) = fs::read_dir(dir) else {
            return Vec::new();
        };
        let mut out = Vec::new();
        for e in entries.flatten() {
            let p = e.path();
            let ext = p.extension().and_then(|x| x.to_str());
            if ext == Some("lock") {
                // a killed session with nothing unsaved leaves only its
                // lock: delete it when nobody holds it and no snapshot exists
                if !p.with_extension("meta").exists()
                    && p.file_stem().and_then(|s| s.to_str()) != Some(self.id.as_str())
                    && let Ok(f) = OpenOptions::new().read(true).write(true).open(&p)
                    && f.try_lock().is_ok()
                {
                    drop(f);
                    let _ = fs::remove_file(&p);
                }
                continue;
            }
            if ext != Some("meta") {
                continue;
            }
            let Some(id) = p.file_stem().and_then(|s| s.to_str()).map(str::to_string) else {
                continue;
            };
            if id == self.id {
                continue;
            }
            // a live session holds its lock; a free (or missing) lock = orphan
            let lock_path = dir.join(format!("{id}.lock"));
            if let Ok(f) = OpenOptions::new().read(true).write(true).open(&lock_path)
                && f.try_lock().is_err()
            {
                continue;
            }
            if let Some(s) = Self::load(dir, &id) {
                out.push(s);
            }
        }
        out.sort_by_key(|s| std::cmp::Reverse(s.saved_at));
        out
    }

    fn load(dir: &Path, id: &str) -> Option<Snapshot> {
        let meta = fs::read_to_string(dir.join(format!("{id}.meta"))).ok()?;
        let text = fs::read_to_string(dir.join(format!("{id}.md"))).ok()?;
        let mut s = Snapshot {
            id: id.to_string(),
            path: None,
            eol: Eol::Lf,
            saved_at: 0,
            text,
        };
        for line in meta.lines() {
            match line.split_once('=') {
                Some(("path", v)) if !v.is_empty() => s.path = Some(PathBuf::from(v)),
                Some(("eol", v)) => s.eol = Eol::from_label(v).unwrap_or(Eol::Lf),
                // snapshots of older versions
                Some(("crlf", "true")) => s.eol = Eol::Crlf,
                Some(("saved", v)) => s.saved_at = v.parse().unwrap_or(0),
                _ => {}
            }
        }
        Some(s)
    }

    /// Deletes the files of an orphan snapshot (after restore or discard).
    pub fn remove(&self, snap: &Snapshot) {
        for ext in ["md", "meta", "lock"] {
            if let Some(p) = self.file(&snap.id, ext) {
                let _ = fs::remove_file(p);
            }
        }
    }

    fn remove_own_snapshot(&mut self) {
        for ext in ["md", "meta"] {
            if let Some(p) = self.file(&self.id, ext) {
                let _ = fs::remove_file(p);
            }
        }
        self.written = false;
    }

    /// Call once per frame. Writes a snapshot when due and removes it when
    /// the document is clean. Returns the seconds until the next snapshot
    /// is due, so the caller can schedule a repaint.
    pub fn tick(&mut self, ed: &Editor, now: f64) -> Option<f64> {
        self.dir.as_ref()?;
        if !ed.modified {
            if self.written {
                self.remove_own_snapshot();
            }
            self.last_version = u64::MAX;
            return None;
        }
        if ed.buffer.version() == self.last_version {
            return None;
        }
        let since = now - self.last_write;
        if since < INTERVAL {
            return Some(INTERVAL - since);
        }
        self.write(ed);
        self.last_write = now;
        None
    }

    fn write(&mut self, ed: &Editor) {
        let (Some(md), Some(meta)) = (self.file(&self.id, "md"), self.file(&self.id, "meta"))
        else {
            return;
        };
        let meta_text = format!(
            "path={}\neol={}\nsaved={}\n",
            ed.path
                .as_ref()
                .map(|p| p.display().to_string())
                .unwrap_or_default(),
            ed.eol.label(),
            unix_now()
        );
        // text first: a meta file always points at a complete text file
        if write_atomic(&md, ed.buffer.text().as_bytes()).is_ok()
            && write_atomic(&meta, meta_text.as_bytes()).is_ok()
        {
            self.last_version = ed.buffer.version();
            self.written = true;
        }
    }

    /// Writes a snapshot right now, ignoring the interval (the terminal is
    /// closing, the program is about to stop after a panic). Keeps the
    /// files when it returns, because the session will not clean up.
    pub fn snapshot_now(&mut self, ed: &Editor) -> bool {
        if self.dir.is_none() || !ed.modified {
            return false;
        }
        if ed.buffer.version() != self.last_version || !self.written {
            self.write(ed);
        }
        self.written
    }

    /// Removes this session's snapshot (normal exit, or the user chose to
    /// throw the changes away).
    pub fn discard(&mut self) {
        if self.written {
            self.remove_own_snapshot();
        }
    }

    /// Test helper: end the session like a crash (keep the files, release
    /// the lock).
    #[cfg(test)]
    fn crash(mut self) {
        self.lock = None;
        self.dir = None; // Drop must not clean up
    }
}

impl Drop for Recovery {
    fn drop(&mut self) {
        // normal end of the process: nothing left to recover
        if !self.written
            && let Some(p) = self.file(&self.id, "lock")
        {
            self.lock = None;
            let _ = fs::remove_file(p);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::editor::{EditCmd, Editor};
    use crate::geometry::cells::CellMarkup;

    fn temp_dir(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!(
            "mdpad-recovery-{tag}-{}-{}",
            std::process::id(),
            unix_now()
        ));
        let _ = fs::remove_dir_all(&d);
        d
    }

    fn dirty_editor() -> Editor {
        let mut ed = Editor::from_recovered("hello", Some(PathBuf::from("notes.md")), Eol::Crlf);
        ed.cursor = ed.buffer.len();
        ed.exec(EditCmd::Insert(" world".into()), &mut CellMarkup::default());
        ed
    }

    #[test]
    fn crashed_session_is_offered_and_live_one_is_not() {
        let dir = temp_dir("crash");
        let ed = dirty_editor();
        let mut a = Recovery::new(Some(dir.clone()));
        assert_eq!(a.tick(&ed, 100.0), None); // first snapshot right away

        // a second window must not see the first one's live snapshot
        let b = Recovery::new(Some(dir.clone()));
        assert!(b.find_orphans().is_empty());

        // first window crashes: now its work is offered
        a.crash();
        let found = b.find_orphans();
        assert_eq!(found.len(), 1);
        let s = &found[0];
        assert_eq!(s.text, ed.buffer.text());
        assert_eq!(s.path.as_deref(), Some(Path::new("notes.md")));
        assert_eq!(s.eol, Eol::Crlf);
        assert_eq!(s.name(), "notes.md");
        b.remove(s);
        assert!(b.find_orphans().is_empty());
        drop(b);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn snapshots_are_throttled_and_removed_when_clean() {
        let dir = temp_dir("throttle");
        let mut ed = dirty_editor();
        let mut r = Recovery::new(Some(dir.clone()));
        assert_eq!(r.tick(&ed, 0.0), None);
        let md = dir.join(format!("{}.md", r.id));
        assert!(md.exists());
        // a new edit 10 s later waits for the interval
        ed.exec(EditCmd::Insert("!".into()), &mut CellMarkup::default());
        let wait = r.tick(&ed, 10.0).expect("not due yet");
        assert!((wait - 20.0).abs() < 1e-6);
        assert_eq!(fs::read_to_string(&md).unwrap(), "hello world");
        assert_eq!(r.tick(&ed, 30.0), None);
        assert_eq!(fs::read_to_string(&md).unwrap(), "hello world!");
        // saving (clean document) deletes the snapshot
        ed.modified = false;
        r.tick(&ed, 31.0);
        assert!(!md.exists());
        drop(r);
        assert_eq!(
            fs::read_dir(&dir).unwrap().count(),
            0,
            "lock file left behind"
        );
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn emergency_snapshot_ignores_the_interval() {
        let dir = temp_dir("emergency");
        let mut ed = dirty_editor();
        let mut r = Recovery::new(Some(dir.clone()));
        r.tick(&ed, 0.0);
        ed.exec(EditCmd::Insert("?".into()), &mut CellMarkup::default());
        assert!(r.tick(&ed, 5.0).is_some(), "periodic snapshot not due yet");
        assert!(r.snapshot_now(&ed));
        let md = dir.join(format!("{}.md", r.id));
        assert_eq!(fs::read_to_string(&md).unwrap(), "hello world?");
        // a clean document has nothing to save
        ed.modified = false;
        assert!(!r.snapshot_now(&ed));
        r.crash();
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn stale_lock_files_are_cleaned_up() {
        let dir = temp_dir("stale");
        // a killed session that had nothing unsaved: only its lock remains
        let dead = Recovery::new(Some(dir.clone()));
        let dead_lock = dir.join(format!("{}.lock", dead.id));
        dead.crash();
        // a live session keeps its lock
        let live = Recovery::new(Some(dir.clone()));
        let live_lock = dir.join(format!("{}.lock", live.id));
        let scanner = Recovery::new(Some(dir.clone()));
        assert!(scanner.find_orphans().is_empty());
        assert!(!dead_lock.exists(), "stale lock removed");
        assert!(live_lock.exists(), "live lock kept");
        drop(live);
        drop(scanner);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn no_directory_means_no_op() {
        let ed = dirty_editor();
        let mut r = Recovery::new(None);
        assert_eq!(r.tick(&ed, 0.0), None);
        assert!(r.find_orphans().is_empty());
    }
}
