//! The client's log setup (docs/ARCHITECTURE.md, Japanese text).
//!
//! `icu_segmenter` reports the missing Chinese/Japanese segmentation model by asking
//! `icu_provider` for it and logging the resulting `DataError`. With `icu_provider`'s `logging`
//! feature on (Cargo.toml) that report is a `log` record whose target is `icu_provider::error`,
//! which Bevy's `LogPlugin` forwards to tracing; the directive below drops it (#734,
//! [0003](../../docs/decisions/0003-ui-toolkit.md) decided to keep the dictionaries out).
//!
//! The directive is target-wide: it hides every ICU4X data error, not just this message. All
//! ICU4X data the client uses is baked in at compile time, so no data error can happen at run
//! time, and a message-scoped filter would need a custom `Layer` for one line that debug builds
//! only. Builds with `debug_assertions` off never made the report at all before the feature was on.

use bevy::log::LogPlugin;

/// `icu_provider`'s module for `DataError`'s log calls: every ICU4X data error has this target.
const ICU_ERROR_TARGET: &str = "icu_provider::error";

/// The client log file's cap; the previous cap is one rotated file (`client.log.1`).
#[cfg(not(target_arch = "wasm32"))]
pub(crate) const LOG_CAP: u64 = 1024 * 1024;
/// The tail a bug report carries (docs/ARCHITECTURE.md, Reports).
#[cfg(not(target_arch = "wasm32"))]
pub(crate) const REPORT_TAIL: usize = 256 * 1024;

/// The client's `LogPlugin`: Bevy's defaults plus a directive that drops ICU4X data errors and,
/// natively, a second layer that appends the same records to `logs/client.log` (#197).
///
/// `RUST_LOG` still wins for whatever it names: Bevy appends the environment's directives after
/// these, so `RUST_LOG=icu_provider=warn` shows the notice again.
pub(crate) fn log_plugin() -> LogPlugin {
    let default = LogPlugin::default();
    LogPlugin {
        filter: format!("{},{ICU_ERROR_TARGET}=off", default.filter),
        #[cfg(not(target_arch = "wasm32"))]
        custom_layer: file_layer,
        ..default
    }
}

/// The file layer. The handle lives in [`LOG`] because `custom_layer` is a plain function pointer.
#[cfg(not(target_arch = "wasm32"))]
fn file_layer(_app: &mut bevy::prelude::App) -> Option<bevy::log::BoxedLayer> {
    use bevy::log::tracing_subscriber::fmt;
    use bevy::log::tracing_subscriber::registry::Registry;
    let layer: fmt::Layer<Registry, _, _, _> =
        fmt::layer::<Registry>().with_ansi(false).with_writer(FileWriter);
    Some(Box::new(layer))
}

/// The last `bytes` of the client log, `client.log` then the tail of `client.log.1` (#197), as
/// UTF-8 the caller makes lossy. Empty when the client has no data area.
#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn recent(bytes: usize) -> Vec<u8> {
    let Some(root) =
        crate::storage::Store::data().and_then(|store| store.root().map(std::path::Path::to_path_buf))
    else {
        return Vec::new();
    };
    recent_in(&root, bytes)
}

/// [`recent`] for a root the tests choose.
#[cfg(not(target_arch = "wasm32"))]
fn recent_in(root: &std::path::Path, bytes: usize) -> Vec<u8> {
    let dir = root.join("logs");
    let mut all = Vec::new();
    for name in ["client.log.1", "client.log"] {
        if let Ok(part) = std::fs::read(dir.join(name)) {
            all.extend_from_slice(&part);
        }
    }
    let start = all.len().saturating_sub(bytes);
    // A tail can start mid-character; the report carries text, so replace a broken edge.
    String::from_utf8_lossy(&all[start..]).into_owned().into_bytes()
}

/// The one open log file: the layer and the reports read it, so it is process-wide.
#[cfg(not(target_arch = "wasm32"))]
static LOG: std::sync::OnceLock<std::sync::Mutex<LogFile>> = std::sync::OnceLock::new();

/// Appends to `logs/client.log`, rotating to `client.log.1` at [`LOG_CAP`].
#[cfg(not(target_arch = "wasm32"))]
struct LogFile {
    root: std::path::PathBuf,
    file: Option<std::fs::File>,
    written: u64,
}

#[cfg(not(target_arch = "wasm32"))]
impl LogFile {
    fn open(root: std::path::PathBuf) -> Self {
        if root.as_os_str().is_empty() {
            return Self {
                root,
                file: None,
                written: 0,
            };
        }
        let dir = root.join("logs");
        let _ = std::fs::create_dir_all(&dir);
        let path = dir.join("client.log");
        let written = std::fs::metadata(&path).map(|meta| meta.len()).unwrap_or(0);
        let file = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&path)
            .ok();
        Self { root, file, written }
    }

    fn write(&mut self, bytes: &[u8]) {
        if self.written + bytes.len() as u64 > LOG_CAP {
            self.rotate();
        }
        use std::io::Write;
        if let Some(file) = &mut self.file
            && file.write_all(bytes).is_ok()
        {
            self.written += bytes.len() as u64;
        }
    }

    fn rotate(&mut self) {
        self.file = None;
        let dir = self.root.join("logs");
        let _ = std::fs::rename(dir.join("client.log"), dir.join("client.log.1"));
        self.file = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(dir.join("client.log"))
            .ok();
        self.written = 0;
    }
}

/// The `MakeWriter` the file layer uses; the file is opened on the first record.
#[cfg(not(target_arch = "wasm32"))]
struct FileWriter;

#[cfg(not(target_arch = "wasm32"))]
impl<'a> bevy::log::tracing_subscriber::fmt::MakeWriter<'a> for FileWriter {
    type Writer = FileHandle;

    fn make_writer(&'a self) -> Self::Writer {
        if LOG.get().is_none() {
            let root = crate::storage::Store::data()
                .and_then(|store| store.root().map(std::path::Path::to_path_buf))
                .unwrap_or_default();
            // A race here loses to another thread's handle, which is the same file.
            let _ = LOG.set(std::sync::Mutex::new(LogFile::open(root)));
        }
        FileHandle
    }
}

#[cfg(not(target_arch = "wasm32"))]
struct FileHandle;

#[cfg(not(target_arch = "wasm32"))]
impl std::io::Write for FileHandle {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        if let Some(log) = LOG.get()
            && let Ok(mut log) = log.lock()
        {
            log.write(bytes);
        }
        Ok(bytes.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use std::sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    };

    use bevy::log::{
        tracing,
        tracing_subscriber::{Layer, filter::EnvFilter, layer::Context, layer::SubscriberExt, registry},
    };

    use super::*;

    /// Counts the events that reach the sink; the filter in front of it decides which do.
    struct Count(Arc<AtomicUsize>);

    impl<S: tracing::Subscriber> Layer<S> for Count {
        fn on_event(&self, _event: &tracing::Event<'_>, _context: Context<'_, S>) {
            self.0.fetch_add(1, Ordering::Relaxed);
        }
    }

    /// An ICU4X data error is dropped and an ordinary warning still reaches the sink.
    #[test]
    fn the_filter_drops_icu4x_data_errors_only() {
        let plugin = log_plugin();
        // `LogPlugin::build_filter_layer` parses `<level>,<filter>`; mirror it.
        let filter = EnvFilter::builder().parse_lossy(format!("{},{}", plugin.level, plugin.filter));
        let seen = Arc::new(AtomicUsize::new(0));
        let subscriber = registry().with(filter).with(Count(seen.clone()));

        tracing::subscriber::with_default(subscriber, || {
            tracing::warn!(target: "icu_provider::error", "ICU4X data error");
            tracing::warn!(target: "bevy_render", "kept");
        });

        assert_eq!(
            seen.load(Ordering::Relaxed),
            1,
            "only bevy_render's warning got through"
        );
    }

    /// `recent` reads the last bytes, reaching into the rotated file for the part before it.
    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn recent_reads_the_last_bytes_across_both_files() {
        let root = std::env::temp_dir().join(format!("iwbtg-log-test-{}-recent", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("logs")).unwrap();
        std::fs::write(root.join("logs/client.log.1"), b"old").unwrap();
        std::fs::write(root.join("logs/client.log"), b"new").unwrap();
        assert_eq!(super::recent_in(&root, 4), b"dnew");
        assert_eq!(super::recent_in(&root, 100), b"oldnew");
        let _ = std::fs::remove_dir_all(&root);
    }

    /// The file rotates to `client.log.1` at the cap, so two files are all that is kept.
    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn the_file_rotates_at_the_cap() {
        let root = std::env::temp_dir().join(format!("iwbtg-log-test-{}-rotate", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let mut log = super::LogFile::open(root.clone());
        log.write(&vec![b'a'; super::LOG_CAP as usize]);
        log.write(b"b");
        assert_eq!(std::fs::read(root.join("logs/client.log")).unwrap(), b"b");
        assert_eq!(
            std::fs::metadata(root.join("logs/client.log.1")).unwrap().len(),
            super::LOG_CAP
        );
        let _ = std::fs::remove_dir_all(&root);
    }
}
