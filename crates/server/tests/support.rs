//! Shared helpers for the integration tests (listed in `tests/it.rs`).

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use sqlx::SqlitePool;
use sqlx::sqlite::SqlitePoolOptions;

static NEXT_DIR: AtomicUsize = AtomicUsize::new(0);

/// Serializes requests that can reach an Argon2 hashing endpoint across the whole `it` binary.
///
/// The server's `HASHING` semaphore and its 2 s `HASH_WAIT` are per process, and plain libtest
/// runs every test in one process in parallel threads, so under load a request can wait past the
/// window and answer a spurious `429`. One slot here keeps at most one hashing request in flight.
static HASH_GATE: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

/// Acquire before every request helper that can register or sign in; see [`HASH_GATE`].
pub async fn hash_slot() -> tokio::sync::MutexGuard<'static, ()> {
    HASH_GATE.lock().await
}

/// A unique folder under the OS temp dir, removed when dropped. SQLite needs a real file for the
/// WAL-mode tests (`sqlite::memory:` ignores WAL).
pub struct TempDir(PathBuf);

impl TempDir {
    pub fn new(tag: &str) -> Self {
        // A time suffix: the pid and the process-local counter both repeat across runs, so
        // neither can make a path unique on its own. Nanoseconds since the epoch are enough; the
        // create-new loop below covers a collision anyway.
        let run = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |since| since.as_nanos());
        Self(create_fresh_dir(&std::env::temp_dir(), tag, run, &NEXT_DIR))
    }

    pub fn path(&self) -> &Path {
        &self.0
    }
}

/// Creates `{base}/iwbtg-server-test-{tag}-{pid}-{run}-{id}`, taking `id` from `next` and retrying
/// on `AlreadyExists`. `create_dir` (not `create_dir_all`) is what makes a folder left behind by
/// a crashed run get skipped rather than silently reused with its old database.
fn create_fresh_dir(base: &Path, tag: &str, run: u128, next: &AtomicUsize) -> PathBuf {
    loop {
        let id = next.fetch_add(1, Ordering::Relaxed);
        let path = base.join(format!(
            "iwbtg-server-test-{tag}-{}-{run}-{id}",
            std::process::id()
        ));
        match std::fs::create_dir(&path) {
            Ok(()) => return path,
            Err(err) if err.kind() == std::io::ErrorKind::AlreadyExists => {}
            Err(err) => panic!("create temp dir {}: {err}", path.display()),
        }
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        // Best effort: on Windows a still-open file can block the delete.
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// A throwaway pool for tests that need the router's state but not a schema.
pub async fn memory_pool() -> SqlitePool {
    SqlitePoolOptions::new()
        .max_connections(1)
        .connect("sqlite::memory:")
        .await
        .expect("open in-memory SQLite")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn assert_empty_dir(path: &Path) {
        assert!(path.is_dir(), "{} is not a directory", path.display());
        assert_eq!(
            std::fs::read_dir(path).expect("read temp dir").count(),
            0,
            "{} is not empty",
            path.display()
        );
    }

    #[test]
    fn same_tag_yields_different_empty_dirs() {
        let first = TempDir::new("dup");
        let second = TempDir::new("dup");
        assert_ne!(first.path(), second.path());
        assert_empty_dir(first.path());
        assert_empty_dir(second.path());
    }

    #[test]
    fn an_occupied_path_is_skipped_not_reused() {
        let base = std::env::temp_dir();
        let next = AtomicUsize::new(0);
        let occupied = base.join(format!("iwbtg-server-test-occupied-{}-7-0", std::process::id()));
        std::fs::create_dir_all(&occupied).expect("create the stale folder");
        std::fs::write(occupied.join("iwbtg.db"), b"stale database").expect("write a stale file");

        let chosen = create_fresh_dir(&base, "occupied", 7, &next);

        assert_ne!(chosen, occupied, "reused a path that already existed");
        assert_empty_dir(&chosen);
        // The stale folder is another run's; leave it alone.
        assert!(occupied.join("iwbtg.db").exists());

        let _ = std::fs::remove_dir_all(&chosen);
        let _ = std::fs::remove_dir_all(&occupied);
    }
}
