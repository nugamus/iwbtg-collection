//! The published catalog and on-demand downloads (m5 C15, #50; docs/ARCHITECTURE.md, Game
//! downloads).
//!
//! `GET /catalog.json` lists every published game with a content-addressed download URL. Browse
//! shows the list; picking a game downloads its `.iwbz` into the client's library with a resumable
//! `Range` request, checks the file's SHA-256 against `content_hash`, and only then renames it into
//! place, so an interrupted or corrupt download never becomes a playable game.
//!
//! The pure half (decoding, URL resolution, search, filters, sort and status) has no Bevy and no
//! IO, so it is tested on its own. The worker half runs off the UI thread in the shape of
//! `updater`: mpsc events into [`CatalogState`], which the screen reads each frame.
//!
//! The signed removal list (`iwbtg_format::removal`) is fetched beside the catalog. The client
//! ships its public key; until the owner supplies the production key this build verifies nothing
//! and deletes nothing, and the removal path is exercised with a fixture key in the tests.

use std::collections::{BTreeMap, BTreeSet};

use bevy::prelude::*;
use serde::Deserialize;

use crate::shell::AppScreen;

/// The catalog URL's file name, and the removal list beside it.
#[cfg_attr(
    target_arch = "wasm32",
    allow(dead_code, reason = "only the native cache reads it")
)]
const CATALOG_FILE: &str = "catalog.json";
const REMOVALS_FILE: &str = "removals.json";
/// A cached catalog this many seconds old is fetched again.
#[cfg_attr(
    target_arch = "wasm32",
    allow(dead_code, reason = "the browser has no catalog worker yet")
)]
pub const CHECK_INTERVAL: f32 = 60.0;

/// The public key the client trusts for removal lists. `None` until the owner supplies the
/// production key printed by `iwbtg removals sign`: fail closed, verify nothing, delete nothing.
#[cfg_attr(
    target_arch = "wasm32",
    allow(dead_code, reason = "the browser has no catalog worker yet")
)]
pub const REMOVAL_PUBLIC_KEY: Option<[u8; 32]> = None;

/// `catalog.json`. The browser shell fetches its own copy when #1127 opens Browse there.
#[cfg_attr(target_arch = "wasm32", allow(dead_code, reason = "web Browse is #1127"))]
#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
pub struct Catalog {
    #[serde(default)]
    pub files: Vec<Entry>,
}

/// One published game. Every field is the server's; a missing optional field is unknown, never a
/// guessed value.
#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct Entry {
    pub id: String,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub version: String,
    #[serde(default)]
    pub format: u32,
    /// Relative to the catalog, `/files/<content_hash>.iwbz`.
    pub url: String,
    #[serde(default)]
    pub filename: String,
    #[serde(default)]
    pub size: u64,
    /// SHA-256 of the `.iwbz`, lowercase hex.
    #[serde(default)]
    pub content_hash: String,
    #[serde(default)]
    pub gameplay_hash: String,
    /// The package's core genre tags; absent when it declares none.
    #[serde(default)]
    pub tags: Option<Vec<String>>,
    #[serde(default)]
    pub creators: Vec<Creator>,
    #[serde(default)]
    pub source: Option<Source>,
    #[serde(default)]
    pub performance: Option<Performance>,
    // The server overlay (docs/format/game-metadata.md): all optional, a missing field is unknown.
    #[serde(default)]
    pub port_status: Option<String>,
    #[serde(default)]
    pub fidelity: Option<String>,
    #[serde(default)]
    pub free_tags: Option<Vec<String>>,
    #[serde(default)]
    pub description: Option<String>,
    #[serde(default)]
    pub known_differences: Option<Vec<String>>,
    #[serde(default)]
    pub stars: Option<f32>,
    /// When this port was released; the only field "Newest ports" may sort by.
    #[serde(default)]
    pub release_date: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct Creator {
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub role: String,
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct Source {
    #[serde(default)]
    pub url: String,
    #[serde(default)]
    pub permission: String,
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct Performance {
    #[serde(default)]
    pub class: String,
    #[serde(default)]
    pub peak_script_units: Option<u64>,
    #[serde(default)]
    pub tick_budget: Option<u64>,
    #[serde(default)]
    pub peak_instances: Option<u64>,
}

/// What a card shows for one game.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Status {
    /// Not downloaded: the button downloads it.
    Available,
    /// Waiting behind another download.
    Queued,
    /// Downloading now; the button is its progress bar.
    Downloading,
    /// The installed copy is the catalog's version.
    Installed,
    /// The catalog has a newer version than the installed copy.
    Update,
    /// On the signed removal list: hidden, named once above the grid.
    Removed,
}

impl Status {
    /// The locale key of the card's label.
    pub fn label(self) -> &'static str {
        crate::locale::text(match self {
            Status::Available => "status_get",
            Status::Queued => "status_queued",
            Status::Downloading => "status_downloading",
            Status::Installed => "status_installed",
            Status::Update => "status_update",
            Status::Removed => "status_removed",
        })
    }
}

/// A download in this session.
#[derive(Clone, Debug, PartialEq)]
pub struct Job {
    pub id: String,
    pub version: String,
    pub phase: JobPhase,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum JobPhase {
    Queued,
    Downloading { done: u64, total: u64 },
}

impl JobPhase {
    /// 0 to 1; a download whose size the catalog did not give stays at zero.
    pub fn fraction(self) -> f32 {
        match self {
            JobPhase::Queued => 0.0,
            JobPhase::Downloading { done, total } if total > 0 => {
                (done as f32 / total as f32).clamp(0.0, 1.0)
            }
            JobPhase::Downloading { .. } => 0.0,
        }
    }
}

/// The status of `entry`: a download job wins, then what is installed.
pub fn status(entry: &Entry, installed: Option<&str>, job: Option<&Job>, removed: bool) -> Status {
    if removed {
        return Status::Removed;
    }
    if let Some(job) = job {
        return match job.phase {
            JobPhase::Queued => Status::Queued,
            JobPhase::Downloading { .. } => Status::Downloading,
        };
    }
    match installed {
        Some(version) if newer(&entry.version, version) => Status::Update,
        Some(_) => Status::Installed,
        None => Status::Available,
    }
}

/// Whether `candidate` is a later dotted version than `installed`. Numeric parts only; a
/// pre-release suffix does not make a version newer, and a missing part counts as zero.
pub fn newer(candidate: &str, installed: &str) -> bool {
    fn parts(version: &str) -> Vec<u64> {
        version
            .trim_start_matches('v')
            .split(['.', '-', '+'])
            .map(|part| {
                let digits: String = part.chars().take_while(char::is_ascii_digit).collect();
                digits.parse().unwrap_or(0)
            })
            .collect()
    }
    let candidate = parts(candidate);
    let installed = parts(installed);
    for at in 0..candidate.len().max(installed.len()) {
        let a = candidate.get(at).copied().unwrap_or(0);
        let b = installed.get(at).copied().unwrap_or(0);
        if a != b {
            return a > b;
        }
    }
    false
}

/// Which games the grid shows.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Sort {
    /// By `release_date`, newest first; unavailable when the catalog has none.
    #[default]
    Newest,
    Title,
    Creator,
    Status,
}

impl Sort {
    pub const ALL: [Sort; 4] = [Sort::Newest, Sort::Title, Sort::Creator, Sort::Status];

    pub fn label(self) -> &'static str {
        crate::locale::text(match self {
            Sort::Newest => "sort_newest",
            Sort::Title => "sort_title",
            Sort::Creator => "sort_creator",
            Sort::Status => "sort_status",
        })
    }
}

/// Whether the sort can be used: "Newest ports" only with a `release_date` to sort by.
pub fn sort_available(sort: Sort, entries: &[Entry]) -> bool {
    match sort {
        Sort::Newest => entries.iter().any(|e| e.release_date.is_some()),
        _ => true,
    }
}

/// How the installed filter reads.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum InstalledFilter {
    #[default]
    Any,
    Installed,
    NotInstalled,
}

impl InstalledFilter {
    pub fn cycle(self) -> Self {
        match self {
            InstalledFilter::Any => InstalledFilter::Installed,
            InstalledFilter::Installed => InstalledFilter::NotInstalled,
            InstalledFilter::NotInstalled => InstalledFilter::Any,
        }
    }

    pub fn label(self) -> &'static str {
        crate::locale::text(match self {
            InstalledFilter::Any => "browse_any_install",
            InstalledFilter::Installed => "browse_installed",
            InstalledFilter::NotInstalled => "browse_not_installed",
        })
    }
}

/// The three filters and the sort (m5 C15). A filter whose data the catalog lacks is unavailable
/// and drawn faded, never guessed.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Filters {
    /// A picked `port_status` (`Ranked`, `Beta`, ...); `None` is every status.
    pub status: Option<String>,
    pub installed: InstalledFilter,
    pub tag: Option<String>,
    pub sort: Sort,
}

impl Filters {
    /// The `port_status` values the catalog offers, in first-seen order.
    pub fn statuses(entries: &[Entry]) -> Vec<String> {
        let mut out: Vec<String> = Vec::new();
        for status in entries.iter().filter_map(|e| e.port_status.as_deref()) {
            if !out.iter().any(|s| s == status) {
                out.push(status.to_owned());
            }
        }
        out
    }

    /// Every tag the catalog offers (package `tags` and the server's `free_tags`), sorted.
    pub fn tags(entries: &[Entry]) -> Vec<String> {
        let mut tags = BTreeSet::new();
        for entry in entries {
            for tag in entry
                .tags
                .iter()
                .flatten()
                .chain(entry.free_tags.iter().flatten())
            {
                tags.insert(tag.clone());
            }
        }
        tags.into_iter().collect()
    }

    /// The next value of the status filter, through `values` and back to all.
    pub fn cycle_status(&mut self, entries: &[Entry]) {
        let values = Self::statuses(entries);
        if values.is_empty() {
            return;
        }
        self.status = match &self.status {
            None => values.first().cloned(),
            Some(current) => {
                let at = values.iter().position(|s| s == current);
                at.and_then(|i| values.get(i + 1)).cloned()
            }
        };
    }

    /// The next value of the tag filter, through `tags` and back to all.
    pub fn cycle_tag(&mut self, entries: &[Entry]) {
        let values = Self::tags(entries);
        if values.is_empty() {
            return;
        }
        self.tag = match &self.tag {
            None => values.first().cloned(),
            Some(current) => {
                let at = values.iter().position(|t| t == current);
                at.and_then(|i| values.get(i + 1)).cloned()
            }
        };
    }

    /// The next sort that has data to sort by.
    pub fn cycle_sort(&mut self, entries: &[Entry]) {
        for _ in 0..Sort::ALL.len() {
            let at = Sort::ALL.iter().position(|s| *s == self.sort).unwrap_or(0);
            self.sort = Sort::ALL[(at + 1) % Sort::ALL.len()];
            if sort_available(self.sort, entries) {
                return;
            }
        }
    }
}

/// Whether `entry` matches `query` by title, creator or tag. Empty matches everything.
pub fn matches(entry: &Entry, query: &str) -> bool {
    let query = query.trim().to_lowercase();
    if query.is_empty() {
        return true;
    }
    let has = |text: &str| text.to_lowercase().contains(&query);
    has(&entry.title)
        || entry.creators.iter().any(|c| has(&c.name))
        || entry.tags.iter().flatten().any(|t| has(t))
        || entry.free_tags.iter().flatten().any(|t| has(t))
        || entry.id.to_lowercase().contains(&query)
}

/// The games the grid shows, filtered, sorted and with removed games left out.
pub fn shown<'a>(
    entries: &'a [Entry],
    installed: &BTreeMap<String, String>,
    jobs: &[Job],
    removed: &BTreeSet<String>,
    query: &str,
    filters: &Filters,
) -> Vec<&'a Entry> {
    let mut out: Vec<&Entry> = entries
        .iter()
        .filter(|entry| !removed.contains(&entry.id))
        .filter(|entry| matches(entry, query))
        .filter(|entry| match &filters.status {
            Some(status) => entry.port_status.as_deref() == Some(status.as_str()),
            None => true,
        })
        .filter(|entry| match filters.installed {
            InstalledFilter::Any => true,
            InstalledFilter::Installed => installed.contains_key(&entry.id),
            InstalledFilter::NotInstalled => !installed.contains_key(&entry.id),
        })
        .filter(|entry| match &filters.tag {
            Some(tag) => {
                entry.tags.iter().flatten().any(|t| t == tag)
                    || entry.free_tags.iter().flatten().any(|t| t == tag)
            }
            None => true,
        })
        .collect();
    out.sort_by(|a, b| match filters.sort {
        Sort::Newest => b
            .release_date
            .cmp(&a.release_date)
            .then_with(|| a.title.to_lowercase().cmp(&b.title.to_lowercase())),
        Sort::Title => a.title.to_lowercase().cmp(&b.title.to_lowercase()),
        Sort::Creator => a
            .creators
            .first()
            .map(|c| c.name.to_lowercase())
            .cmp(&b.creators.first().map(|c| c.name.to_lowercase()))
            .then_with(|| a.title.to_lowercase().cmp(&b.title.to_lowercase())),
        Sort::Status => status_rank(a, installed, jobs)
            .cmp(&status_rank(b, installed, jobs))
            .then_with(|| a.title.to_lowercase().cmp(&b.title.to_lowercase())),
    });
    out
}

/// The order the status sort puts the states in: installed, update, available, then jobs.
fn status_rank(entry: &Entry, installed: &BTreeMap<String, String>, jobs: &[Job]) -> u8 {
    let job = jobs.iter().find(|j| j.id == entry.id);
    match status(entry, installed.get(&entry.id).map(String::as_str), job, false) {
        Status::Installed => 0,
        Status::Update => 1,
        Status::Available => 2,
        Status::Queued => 3,
        Status::Downloading => 4,
        Status::Removed => 5,
    }
}

/// Resolves `relative` (the catalog's `url`) against the configured catalog URL.
#[cfg_attr(target_arch = "wasm32", allow(dead_code, reason = "web Browse is #1127"))]
pub fn resolve_url(catalog_url: &str, relative: &str) -> String {
    if relative.starts_with("http://") || relative.starts_with("https://") {
        return relative.to_owned();
    }
    let origin_end = catalog_url
        .find("://")
        .and_then(|scheme| catalog_url[scheme + 3..].find('/').map(|at| scheme + 3 + at))
        .unwrap_or(catalog_url.len());
    if relative.starts_with('/') {
        return format!("{}{relative}", &catalog_url[..origin_end]);
    }
    let dir_end = catalog_url.rfind('/').map_or(origin_end, |at| at + 1);
    format!("{}{relative}", &catalog_url[..dir_end])
}

/// The removal list's URL: `removals.json` beside `catalog.json`.
#[cfg_attr(target_arch = "wasm32", allow(dead_code, reason = "web Browse is #1127"))]
pub fn removals_url(catalog_url: &str) -> String {
    resolve_url(catalog_url, REMOVALS_FILE)
}

/// What the catalog state is doing, for the screen's quiet status line.
#[cfg_attr(
    target_arch = "wasm32",
    allow(dead_code, reason = "only the native worker fetches the catalog")
)]
#[derive(Clone, Debug, Default, PartialEq)]
pub enum Phase {
    /// No `--catalog`: Browse has nothing to list.
    #[default]
    Idle,
    /// Reading the catalog (the cached copy stays on screen meanwhile).
    Fetching,
    Ready,
    /// The last fetch failed; the cached copy, if any, stays on screen.
    Failed(String),
}

/// The catalog's data and this session's downloads, read by Browse and the bell.
#[derive(Resource, Debug, Default)]
pub struct CatalogState {
    /// The configured catalog URL; `None` lists nothing. The browser shell fetches its own
    /// catalog when #1127 opens Browse there.
    #[cfg_attr(target_arch = "wasm32", allow(dead_code, reason = "web Browse is #1127"))]
    pub url: Option<String>,
    /// What the last fetch is doing; the native worker sets it.
    #[cfg_attr(target_arch = "wasm32", allow(dead_code, reason = "web Browse is #1127"))]
    pub phase: Phase,
    pub entries: Vec<Entry>,
    /// id to installed version, read from the library's manifests.
    pub installed: BTreeMap<String, String>,
    pub jobs: Vec<Job>,
    /// Games on the verified removal list: hidden from the grid.
    pub removed: BTreeSet<String>,
    /// The last removal's line, shown once above the grid.
    pub removed_line: Option<String>,
    /// The `browse.catalog` scene: fixture data, no worker.
    pub preview: bool,
}

impl CatalogState {
    /// The job for `id`, if one is running.
    pub fn job(&self, id: &str) -> Option<&Job> {
        self.jobs.iter().find(|job| job.id == id)
    }

    /// The status of `entry`.
    pub fn status(&self, entry: &Entry) -> Status {
        status(
            entry,
            self.installed.get(&entry.id).map(String::as_str),
            self.job(&entry.id),
            self.removed.contains(&entry.id),
        )
    }

    /// The grid's rows for `query` and `filters`.
    pub fn shown<'a>(&'a self, query: &str, filters: &Filters) -> Vec<&'a Entry> {
        shown(
            &self.entries,
            &self.installed,
            &self.jobs,
            &self.removed,
            query,
            filters,
        )
    }
}

// ---------------------------------------------------------------------------------------------
// The worker (native only): fetch, re-check, download.
// ---------------------------------------------------------------------------------------------

#[cfg(not(target_arch = "wasm32"))]
mod worker {
    use std::fs;
    use std::io::{Read, Write};
    use std::path::{Path, PathBuf};
    use std::sync::Mutex;
    use std::sync::mpsc::{self, Receiver, Sender};
    use std::time::Duration;

    use bevy::prelude::Resource;
    use sha2::{Digest, Sha256};

    use super::{CATALOG_FILE, Catalog, Entry, removals_url, resolve_url};
    use crate::storage::Store;

    const USER_AGENT: &str = "iwbtg-collection-client";
    /// The catalog and removal list are small; a bad server must not fill memory.
    const MAX_JSON: u64 = 4 * 1024 * 1024;

    /// What the app asks the worker to do.
    #[derive(Debug)]
    pub enum Request {
        Check,
        Download(Box<Entry>),
    }

    /// What the worker reports back.
    #[derive(Debug)]
    pub enum Event {
        Catalog(Result<Catalog, String>),
        /// `Ok(None)` is a 404: no removals. `Err` keeps the cached list.
        Removed(Result<Option<Vec<u8>>, String>),
        Progress {
            id: String,
            done: u64,
            total: u64,
        },
        Done {
            id: String,
        },
        Failed {
            id: String,
            message: String,
        },
    }

    /// The worker thread's handles. The receiver sits behind a `Mutex` because a Bevy resource
    /// must be `Sync` and `mpsc::Receiver` is not; only the main thread locks it.
    #[derive(Resource)]
    pub struct Worker {
        pub tx: Sender<Request>,
        pub rx: Mutex<Receiver<Event>>,
    }

    /// Starts the worker. `url` is the catalog the flags named; `None` only reports an empty
    /// catalog.
    pub fn start(url: Option<String>) -> Worker {
        let (request_tx, request_rx) = mpsc::channel::<Request>();
        let (event_tx, event_rx) = mpsc::channel::<Event>();
        let spawned = std::thread::Builder::new()
            .name("iwbtg-catalog".to_owned())
            .spawn(move || {
                let agent = agent();
                for request in request_rx {
                    match request {
                        Request::Check => check(url.as_deref(), agent.as_ref(), &event_tx),
                        Request::Download(entry) => {
                            let Some(url) = url.as_deref() else {
                                let _ = event_tx.send(Event::Failed {
                                    id: entry.id.clone(),
                                    message: "no catalog is configured".to_owned(),
                                });
                                continue;
                            };
                            let result = download(&entry, url, &event_tx);
                            if let Err(message) = result {
                                let _ = event_tx.send(Event::Failed {
                                    id: entry.id.clone(),
                                    message,
                                });
                            }
                        }
                    }
                }
            })
            .is_ok();
        if !spawned {
            // No thread: every request fails quietly, and the UI shows the offline line.
        }
        Worker {
            tx: request_tx,
            rx: Mutex::new(event_rx),
        }
    }

    impl Worker {
        /// Sends a request unless the worker is missing; a closed worker fails silently (the
        /// catalog is optional).
        pub fn send(&self, request: Request) {
            let _ = self.tx.send(request);
        }

        pub fn poll(&self) -> Option<Event> {
            self.rx
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .try_recv()
                .ok()
        }
    }

    /// The data store's root, where `library/` lives.
    pub fn library_root() -> Option<PathBuf> {
        Store::data().and_then(|store| store.root().map(Path::to_owned))
    }

    fn agent() -> Option<ureq::Agent> {
        let found = rustls_native_certs::load_native_certs();
        if found.certs.is_empty() {
            return None;
        }
        let certs: Vec<ureq::tls::Certificate<'static>> = found
            .certs
            .iter()
            .map(|der| ureq::tls::Certificate::from_der(der.as_ref()).to_owned())
            .collect();
        let tls = ureq::tls::TlsConfig::builder()
            .root_certs(ureq::tls::RootCerts::new_with_certs(&certs))
            .build();
        Some(
            ureq::Agent::config_builder()
                .tls_config(tls)
                .timeout_global(Some(Duration::from_secs(120)))
                // 206 and 416 are answers, not errors.
                .http_status_as_error(false)
                .build()
                .into(),
        )
    }

    fn check(url: Option<&str>, agent: Option<&ureq::Agent>, tx: &Sender<Event>) {
        let Some(url) = url else {
            let _ = tx.send(Event::Catalog(Ok(Catalog::default())));
            return;
        };
        let Some(agent) = agent else {
            let _ = tx.send(Event::Catalog(
                Err("no system certificates were found".to_owned()),
            ));
            return;
        };
        match get_json(agent, url) {
            Ok(bytes) => match serde_json::from_slice::<Catalog>(&bytes) {
                Ok(catalog) => {
                    cache(CATALOG_FILE, &bytes);
                    let _ = tx.send(Event::Catalog(Ok(catalog)));
                }
                Err(e) => {
                    let _ = tx.send(Event::Catalog(Err(format!("the catalog did not read: {e}"))));
                }
            },
            Err(e) => {
                let _ = tx.send(Event::Catalog(Err(e)));
            }
        }
        let removals = removals_url(url);
        match get_status(agent, &removals) {
            Ok((404, _)) => {
                let _ = tx.send(Event::Removed(Ok(None)));
            }
            Ok((status, bytes)) if (200..300).contains(&status) => {
                // Only the app caches it, after the signature verifies: a bad publish must not
                // replace the list the last start trusted.
                let _ = tx.send(Event::Removed(Ok(Some(bytes))));
            }
            Ok((status, _)) => {
                // A broken publish (503) deletes nothing and keeps the cached list.
                let _ = tx.send(Event::Removed(Err(format!("the removal list answered {status}"))));
            }
            Err(e) => {
                let _ = tx.send(Event::Removed(Err(e)));
            }
        }
    }

    fn get_json(agent: &ureq::Agent, url: &str) -> Result<Vec<u8>, String> {
        let (status, bytes) = get_status(agent, url)?;
        if (200..300).contains(&status) {
            Ok(bytes)
        } else {
            Err(format!("the catalog answered {status}"))
        }
    }

    fn get_status(agent: &ureq::Agent, url: &str) -> Result<(u16, Vec<u8>), String> {
        let mut response = agent
            .get(url)
            .header("User-Agent", USER_AGENT)
            .call()
            .map_err(|e| format!("the server could not be reached: {e}"))?;
        let status = response.status().as_u16();
        let bytes = response
            .body_mut()
            .with_config()
            .limit(MAX_JSON)
            .read_to_vec()
            .map_err(|e| format!("the server's answer did not read: {e}"))?;
        Ok((status, bytes))
    }

    /// Writes the cached copy a later offline start reads. The cache is under the data store so
    /// an interrupted start still knows what the catalog said.
    pub fn cache(name: &str, bytes: &[u8]) {
        let Some(store) = Store::data() else {
            return;
        };
        let _ = store.write(&format!("catalog/{name}"), bytes);
    }

    /// Reads the cached copy from an earlier run, if any.
    pub fn cached(name: &str) -> Option<Vec<u8>> {
        Store::data()?.read(&format!("catalog/{name}")).ok().flatten()
    }

    /// Downloads `entry` into `<library>/<id>.iwbz`, resuming a `.part` from its length. The
    /// completed file is checked against `content_hash` before it is renamed into place.
    pub fn download(entry: &Entry, catalog_url: &str, tx: &Sender<Event>) -> Result<(), String> {
        let root = library_root().ok_or("there is no data folder to install games in")?;
        download_to(&root.join("library"), entry, catalog_url, tx)
    }

    /// [`download`] into an explicit `library` folder, so a test does not touch the player's
    /// data folder.
    pub fn download_to(
        library: &Path,
        entry: &Entry,
        catalog_url: &str,
        tx: &Sender<Event>,
    ) -> Result<(), String> {
        fs::create_dir_all(library).map_err(|e| format!("the library folder could not be made: {e}"))?;
        let part = library.join(format!("{}.part", entry.id));
        let installed = library.join(format!("{}.iwbz", entry.id));
        let url = resolve_url(catalog_url, &entry.url);
        let agent = agent().ok_or("no system certificates were found")?;

        // A part longer than the published file cannot be a prefix of it.
        let mut have = fs::metadata(&part).map(|m| m.len()).unwrap_or(0);
        if have > entry.size {
            let _ = fs::remove_file(&part);
            have = 0;
        }
        let _ = tx.send(Event::Progress {
            id: entry.id.clone(),
            done: have,
            total: entry.size,
        });

        let mut retried = false;
        loop {
            let mut response = agent
                .get(&url)
                .header("User-Agent", USER_AGENT)
                .header("Range", &format!("bytes={have}-"))
                .call()
                .map_err(|e| format!("the download could not be started: {e}"))?;
            match response.status().as_u16() {
                206 => {
                    append(&part, &mut response, have, entry.size, &entry.id, tx)?;
                    break;
                }
                200 => {
                    // The server ignored the range: start over from zero.
                    let mut file = fs::File::create(&part)
                        .map_err(|e| format!("the download could not be saved: {e}"))?;
                    copy(&mut response, &mut file, 0, entry.size, &entry.id, tx)?;
                    break;
                }
                416 if !retried => {
                    // The part does not fit the published file: it is bad.
                    let _ = fs::remove_file(&part);
                    have = 0;
                    retried = true;
                }
                416 => {
                    let _ = fs::remove_file(&part);
                    return Err("the download could not be resumed".to_owned());
                }
                status => return Err(format!("the download answered {status}")),
            }
        }

        let digest = sha256_file(&part).map_err(|e| format!("the download could not be checked: {e}"))?;
        if !digest.eq_ignore_ascii_case(entry.content_hash.trim()) {
            let _ = fs::remove_file(&part);
            return Err("the download did not match its hash, so it was deleted".to_owned());
        }
        // A rename onto the installed file replaces it, so an update never leaves a half file.
        fs::rename(&part, &installed).map_err(|e| format!("the download could not be installed: {e}"))?;
        let _ = tx.send(Event::Done { id: entry.id.clone() });
        Ok(())
    }

    fn append(
        part: &Path,
        response: &mut ureq::http::Response<ureq::Body>,
        have: u64,
        total: u64,
        id: &str,
        tx: &Sender<Event>,
    ) -> Result<(), String> {
        let mut file = fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(part)
            .map_err(|e| format!("the download could not be saved: {e}"))?;
        copy(response, &mut file, have, total, id, tx)
    }

    fn copy(
        response: &mut ureq::http::Response<ureq::Body>,
        file: &mut fs::File,
        mut done: u64,
        total: u64,
        id: &str,
        tx: &Sender<Event>,
    ) -> Result<(), String> {
        let mut reader = response.body_mut().as_reader();
        let mut buffer = [0u8; 64 * 1024];
        // A grid rebuild per chunk would churn the page: about 50 steps per download is enough.
        let step = (total / 50).max(256 * 1024);
        let mut sent = done;
        loop {
            let read = reader
                .read(&mut buffer)
                // Keep the part: the bytes are a valid prefix and the next start resumes.
                .map_err(|e| format!("the download stopped: {e}"))?;
            if read == 0 {
                return Ok(());
            }
            file.write_all(&buffer[..read])
                .map_err(|e| format!("the download could not be saved: {e}"))?;
            done += read as u64;
            if done == total || done - sent >= step {
                sent = done;
                let _ = tx.send(Event::Progress {
                    id: id.to_owned(),
                    done,
                    total,
                });
            }
        }
    }

    /// The file's SHA-256, lowercase hex, read in chunks so a large package is never buffered.
    fn sha256_file(path: &Path) -> Result<String, std::io::Error> {
        let mut file = fs::File::open(path)?;
        let mut hash = Sha256::new();
        let mut buffer = [0u8; 64 * 1024];
        loop {
            let read = file.read(&mut buffer)?;
            if read == 0 {
                break;
            }
            hash.update(&buffer[..read]);
        }
        let mut out = String::with_capacity(64);
        for byte in hash.finalize() {
            out.push_str(&format!("{byte:02x}"));
        }
        Ok(out)
    }

    /// Deletes the listed library copies, except `playing` (a run in progress keeps its file
    /// until the next start). Returns how many files went.
    pub fn delete_removed(root: &Path, ids: &[String], playing: Option<&str>) -> Result<usize, String> {
        let mut count = 0;
        for id in ids {
            if Some(id.as_str()) == playing {
                continue;
            }
            match fs::remove_file(root.join("library").join(format!("{id}.iwbz"))) {
                Ok(()) => count += 1,
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                Err(e) => return Err(format!("{id} could not be removed: {e}")),
            }
        }
        Ok(count)
    }
}

#[cfg(not(target_arch = "wasm32"))]
pub use worker::Worker;

// ---------------------------------------------------------------------------------------------
// The browser store: Cache Storage, because a package is far past localStorage's limit.
// ---------------------------------------------------------------------------------------------

#[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
pub mod web_cache {
    //! The browser's package store (m5 C15, #50). Packages go to Cache Storage under
    //! `/catalog-files/<id>.iwbz`; the browser shell does not open Browse yet (#1127), so this
    //! backend is landed behind the same catalog interface and nothing calls it.
    #![allow(dead_code, reason = "the web shell opens Browse in #1127")]

    use wasm_bindgen_futures::JsFuture;
    use web_sys::wasm_bindgen::JsCast;

    const CACHE: &str = "iwbtg-catalog-v1";

    fn window() -> Result<web_sys::Window, String> {
        web_sys::window().ok_or_else(|| "there is no browser window".to_owned())
    }

    async fn cache() -> Result<web_sys::Cache, String> {
        let storage = window()?
            .caches()
            .map_err(|e| format!("Cache Storage is unavailable: {e:?}"))?;
        let promise = storage.open(CACHE);
        let opened = JsFuture::from(promise)
            .await
            .map_err(|e| format!("Cache Storage could not be opened: {e:?}"))?;
        opened
            .dyn_into::<web_sys::Cache>()
            .map_err(|_| "Cache Storage returned an unexpected value".to_owned())
    }

    /// The request key a package is stored under.
    fn key(id: &str) -> String {
        format!("/catalog-files/{id}.iwbz")
    }

    /// Stores a verified package.
    pub async fn put(id: &str, bytes: &[u8]) -> Result<(), String> {
        let mut body = bytes.to_vec();
        let response = web_sys::Response::new_with_opt_u8_array(Some(&mut body))
            .map_err(|e| format!("the package could not be packed: {e:?}"))?;
        let promise = cache().await?.put_with_str(&key(id), &response);
        JsFuture::from(promise)
            .await
            .map_err(|e| format!("the package could not be cached: {e:?}"))?;
        Ok(())
    }

    /// The cached package's bytes, if it is there.
    pub async fn get(id: &str) -> Option<Vec<u8>> {
        let cache = cache().await.ok()?;
        let request = web_sys::Request::new_with_str(&key(id)).ok()?;
        let promise = cache.match_with_request(&request);
        let response = JsFuture::from(promise).await.ok()?;
        if response.is_undefined() || response.is_null() {
            return None;
        }
        let response = response.dyn_into::<web_sys::Response>().ok()?;
        let promise = response.array_buffer().ok()?;
        let buffer = JsFuture::from(promise).await.ok()?;
        let array = js_sys::Uint8Array::new(&buffer);
        Some(array.to_vec())
    }

    /// A cached package handed to the same in-memory opener the page's fetch uses.
    pub async fn open(id: &str) -> Result<crate::package::Package, String> {
        let bytes = get(id).await.ok_or_else(|| format!("{id} is not downloaded"))?;
        crate::package::from_iwbz_bytes(&bytes, false, &key(id)).map_err(|e| e.to_string())
    }
}

// ---------------------------------------------------------------------------------------------
// The plugin: state, fetch on open, downloads and removal application.
// ---------------------------------------------------------------------------------------------

/// The catalog's command-line flags.
#[derive(clap::Args, Debug, Default)]
pub struct CatalogArgs {
    /// Browse the catalog at this URL, e.g. `http://127.0.0.1:8080/catalog.json`.
    #[arg(long, value_name = "URL")]
    pub catalog: Option<String>,
    /// The `browse.catalog` scene: open Browse over a fixture catalog (no network).
    #[arg(skip)]
    pub browse_preview: bool,
}

pub struct CatalogPlugin {
    pub url: Option<String>,
    pub preview: bool,
}

/// The catalog's place in the module list (`lib.rs`).
pub struct Registration;

impl crate::registration::ClientModule for Registration {
    type Args = CatalogArgs;

    fn add(app: &mut App, args: CatalogArgs, _startup: &crate::registration::Startup) {
        app.add_plugins(CatalogPlugin {
            url: args.catalog,
            preview: args.browse_preview,
        });
    }
}

impl Plugin for CatalogPlugin {
    fn build(&self, app: &mut App) {
        let mut state = CatalogState {
            url: self.url.clone(),
            preview: self.preview,
            ..default()
        };
        if self.preview {
            state = fixture();
        } else {
            // The last run's catalog shows at once, before the first fetch answers.
            #[cfg(not(target_arch = "wasm32"))]
            if let Some(bytes) = worker::cached(CATALOG_FILE)
                && let Ok(catalog) = serde_json::from_slice::<Catalog>(&bytes)
            {
                state.entries = catalog.files;
                state.phase = Phase::Ready;
            }
        }
        if !self.preview && self.url.is_some() {
            state.phase = Phase::Fetching;
        }
        app.insert_resource(state).add_message::<DownloadRequest>();
        #[cfg(not(target_arch = "wasm32"))]
        {
            let worker = worker::start(self.url.clone());
            if !self.preview && self.url.is_some() {
                worker.send(worker::Request::Check);
            }
            app.insert_resource(worker).add_systems(
                Update,
                (poll, apply_cached, check_timer, sync_notifications, on_download),
            );
        }
        app.add_systems(OnEnter(AppScreen::Browse), installed_versions);
    }
}

/// Reads the library's manifests for the installed versions Browse compares against.
#[cfg_attr(
    target_arch = "wasm32",
    allow(unused_mut, reason = "the browser library is Cache Storage, not a folder")
)]
fn installed_versions(mut state: ResMut<CatalogState>) {
    #[cfg(target_arch = "wasm32")]
    let _ = &state;
    #[cfg(not(target_arch = "wasm32"))]
    {
        // A scene's fixture is the whole world: never read this machine's library into it.
        if state.preview {
            return;
        }
        let mut installed = BTreeMap::new();
        for path in crate::import::library_from_data() {
            let Ok(files) = crate::package::read_manifest(&path) else {
                continue;
            };
            let Some(text) = files.get("game.toml").and_then(|b| std::str::from_utf8(b).ok()) else {
                continue;
            };
            if let Ok(manifest) = iwbtg_format::manifest::Manifest::parse(text) {
                installed.insert(manifest.id.get_ref().clone(), manifest.version.get_ref().clone());
            }
        }
        if state.installed != installed {
            state.installed = installed;
        }
    }
}

/// On the first frame, applies the last verified removal list from the cache, so an offline
/// start still deletes what a previous start was told to. A run already open keeps its file.
#[cfg(not(target_arch = "wasm32"))]
fn apply_cached(
    mut state: ResMut<CatalogState>,
    loaded: Option<Res<crate::shell::LoadedPackage>>,
    mut done: Local<bool>,
) {
    if *done {
        return;
    }
    *done = true;
    if state.preview || state.url.is_none() {
        return;
    }
    let Some(bytes) = worker::cached(REMOVALS_FILE) else {
        return;
    };
    let playing = loaded.as_deref().map(|p| p.pkg.def.id.clone());
    if let Ok(ids) = apply_removals(&bytes, REMOVAL_PUBLIC_KEY, playing.as_deref())
        && !ids.is_empty()
    {
        let count = ids.len();
        for id in &ids {
            state.installed.remove(id);
        }
        state.removed.extend(ids);
        state.removed_line = Some(crate::locale::format("browse_removed", &[("count", &count)]));
    }
}

/// Asks the worker for the catalog and the removal list again when a minute has passed.
#[cfg(not(target_arch = "wasm32"))]
fn check_timer(
    time: Res<Time>,
    screen: Option<Res<State<AppScreen>>>,
    mut state: ResMut<CatalogState>,
    worker: Res<Worker>,
    mut elapsed: Local<f32>,
) {
    if state.preview || state.url.is_none() || screen.is_none_or(|s| *s.get() != AppScreen::Browse) {
        return;
    }
    *elapsed += time.delta_secs();
    if *elapsed < CHECK_INTERVAL {
        return;
    }
    *elapsed = 0.0;
    state.phase = Phase::Fetching;
    worker.send(worker::Request::Check);
}

/// Applies the worker's answers and starts queued downloads one at a time.
#[cfg(not(target_arch = "wasm32"))]
#[allow(
    clippy::too_many_arguments,
    reason = "the worker's answers each update a different part"
)]
fn poll(
    worker: Res<Worker>,
    mut state: ResMut<CatalogState>,
    loaded: Option<Res<crate::shell::LoadedPackage>>,
) {
    // The receiver holds one answer; drain every one that has arrived.
    while let Some(event) = worker.poll() {
        match event {
            worker::Event::Catalog(Ok(catalog)) => {
                state.entries = catalog.files;
                state.phase = Phase::Ready;
            }
            worker::Event::Catalog(Err(message)) => {
                state.phase = Phase::Failed(message);
            }
            worker::Event::Removed(Ok(Some(bytes))) => {
                let playing = loaded.as_deref().map(|p| p.pkg.def.id.clone());
                match apply_removals(&bytes, REMOVAL_PUBLIC_KEY, playing.as_deref()) {
                    Ok(ids) => {
                        worker::cache(REMOVALS_FILE, &bytes);
                        if !ids.is_empty() {
                            for id in &ids {
                                state.installed.remove(id);
                            }
                            state.removed.extend(ids.iter().cloned());
                            state.removed_line =
                                Some(crate::locale::format("browse_removed", &[("count", &ids.len())]));
                        }
                    }
                    Err(_) => {
                        // Fail closed: a bad signature, a broken list or no production key
                        // deletes nothing and keeps the cached list.
                    }
                }
            }
            worker::Event::Removed(Ok(None) | Err(_)) => {}
            worker::Event::Progress { id, done, total } => {
                if let Some(job) = state.jobs.iter_mut().find(|job| job.id == id) {
                    job.phase = JobPhase::Downloading { done, total };
                }
            }
            worker::Event::Done { id } => {
                let version = state
                    .jobs
                    .iter()
                    .find(|job| job.id == id)
                    .map(|job| job.version.clone())
                    .unwrap_or_default();
                let title = state
                    .entries
                    .iter()
                    .find(|entry| entry.id == id)
                    .map(|entry| entry.title.clone())
                    .unwrap_or_else(|| id.clone());
                state.jobs.retain(|job| job.id != id);
                state.installed.insert(id.clone(), version);
                crate::ui::notice::post(
                    crate::ui::notice::Kind::Library,
                    &crate::locale::format("browse_downloaded", &[("title", &title)]),
                );
                start_next(&mut state, &worker);
            }
            worker::Event::Failed { id, message } => {
                let title = state
                    .entries
                    .iter()
                    .find(|entry| entry.id == id)
                    .map(|entry| entry.title.clone())
                    .unwrap_or_else(|| id.clone());
                state.jobs.retain(|job| job.id != id);
                crate::ui::notice::post(
                    crate::ui::notice::Kind::Library,
                    &crate::locale::format("browse_download_failed", &[("title", &title), ("why", &message)]),
                );
                start_next(&mut state, &worker);
            }
        }
    }
}

/// A screen asked for a game's download (Browse's card and its big button, #50).
#[derive(Message, Clone, Debug)]
pub struct DownloadRequest(pub Entry);

/// Queues `entry` for download: one runs, the rest wait and say so.
#[cfg(not(target_arch = "wasm32"))]
fn queue(state: &mut CatalogState, worker: &Worker, entry: Entry) {
    if state.jobs.iter().any(|job| job.id == entry.id) {
        return;
    }
    state.jobs.push(Job {
        id: entry.id.clone(),
        version: entry.version.clone(),
        phase: JobPhase::Queued,
    });
    start_next(state, worker);
}

#[cfg(not(target_arch = "wasm32"))]
fn on_download(
    mut requests: MessageReader<DownloadRequest>,
    mut state: ResMut<CatalogState>,
    worker: Res<Worker>,
) {
    for request in requests.read() {
        queue(&mut state, &worker, request.0.clone());
    }
}

/// Sends the first queued job when nothing is downloading, marking it downloading so a second
/// call cannot send it twice.
#[cfg(not(target_arch = "wasm32"))]
fn start_next(state: &mut CatalogState, worker: &Worker) {
    let busy = state
        .jobs
        .iter()
        .any(|job| matches!(job.phase, JobPhase::Downloading { .. }));
    if busy {
        return;
    }
    let Some(at) = state.jobs.iter().position(|job| job.phase == JobPhase::Queued) else {
        return;
    };
    let id = state.jobs[at].id.clone();
    let Some(entry) = state.entries.iter().find(|e| e.id == id).cloned() else {
        return;
    };
    state.jobs[at].phase = JobPhase::Downloading {
        done: 0,
        total: entry.size,
    };
    worker.send(worker::Request::Download(Box::new(entry)));
}

/// Feeds the bell's In progress part from the running jobs.
#[cfg(not(target_arch = "wasm32"))]
fn sync_notifications(
    state: Res<CatalogState>,
    mut notices: Option<ResMut<crate::ui::notifications::Notifications>>,
) {
    let Some(notices) = notices.as_mut() else {
        return;
    };
    let progress: Vec<crate::ui::notifications::Progress> = state
        .jobs
        .iter()
        .map(|job| {
            let title = state
                .entries
                .iter()
                .find(|entry| entry.id == job.id)
                .map(|entry| entry.title.clone())
                .unwrap_or_else(|| job.id.clone());
            let total = state
                .entries
                .iter()
                .find(|entry| entry.id == job.id)
                .map_or(0, |entry| entry.size);
            crate::ui::notifications::Progress {
                title,
                done: match job.phase {
                    JobPhase::Queued => 0,
                    JobPhase::Downloading { done, .. } => done,
                },
                total,
            }
        })
        .collect();
    notices.set_progress(progress);
}

/// Parses and verifies a removal list, deletes the listed library copies and returns their ids.
/// `key` is the client's embedded key; `None` fails closed. A bad signature or shape touches
/// nothing.
#[cfg(not(target_arch = "wasm32"))]
pub fn apply_removals(
    bytes: &[u8],
    key: Option<[u8; 32]>,
    playing: Option<&str>,
) -> Result<Vec<String>, String> {
    let root = worker::library_root().ok_or("there is no data folder")?;
    apply_removals_in(&root, bytes, key, playing)
}

/// [`apply_removals`] in an explicit data folder, so a test does not touch the player's library.
#[cfg(not(target_arch = "wasm32"))]
pub fn apply_removals_in(
    root: &std::path::Path,
    bytes: &[u8],
    key: Option<[u8; 32]>,
    playing: Option<&str>,
) -> Result<Vec<String>, String> {
    let list = iwbtg_format::removal::parse(bytes).map_err(|e| e.to_string())?;
    let key = key.ok_or("no removal key is embedded in this build")?;
    iwbtg_format::removal::verify(&list, &key).map_err(|e| e.to_string())?;
    let ids: Vec<String> = list
        .removals
        .iter()
        .map(|removal| removal.package_id.clone())
        .collect();
    worker::delete_removed(root, &ids, playing)?;
    Ok(ids)
}

// ---------------------------------------------------------------------------------------------
// The scene fixture.
// ---------------------------------------------------------------------------------------------

/// The `browse.catalog` scene's six cards, one of each state, plus a removal.
fn fixture() -> CatalogState {
    let creator = |name: &str| Creator {
        name: name.to_owned(),
        role: "author".to_owned(),
    };
    let entry = |id: &str, title: &str, version: &str, by: &str, tags: &[&str], status: &str| Entry {
        id: id.to_owned(),
        title: title.to_owned(),
        version: version.to_owned(),
        format: 1,
        url: format!("/files/{id}.iwbz"),
        filename: format!("{id}.iwbz"),
        size: 14_680_064,
        content_hash: "0".repeat(64),
        gameplay_hash: "0".repeat(64),
        tags: Some(tags.iter().map(|t| (*t).to_owned()).collect()),
        creators: vec![creator(by)],
        source: None,
        performance: None,
        port_status: Some(status.to_owned()),
        fidelity: None,
        free_tags: None,
        description: Some(
            "The catalog's description of the game, two or three lines, from the package. \
                 Nothing here is written by us."
                .to_owned(),
        ),
        known_differences: None,
        stars: None,
        release_date: Some("2026-11-20".to_owned()),
    };
    let entries = vec![
        entry(
            "animus",
            "I wanna be the Animus",
            "1.0",
            "[creator]",
            &["Needle", "Adventure"],
            "Ranked",
        ),
        entry(
            "machinary",
            "I wanna be the Machinary",
            "1.0",
            "メガビリー",
            &["Adventure"],
            "Beta",
        ),
        entry(
            "spook",
            "I wanna go the Spook House",
            "1.2",
            "Sephalos, Patrickgh3",
            &["Trap"],
            "Ranked",
        ),
        entry(
            "kaenbyou",
            "I wanna be the Kaenbyou",
            "1.0",
            "Kira☆~Kira☆~",
            &["Needle"],
            "Ranked",
        ),
        entry(
            "feather",
            "I wanna get the Rainbow feather",
            "1.0",
            "[creator]",
            &["Adventure"],
            "Beta",
        ),
        entry(
            "newyear",
            "I wanna eat the New Year!",
            "1.0",
            "[creator]",
            &["Trap"],
            "Loved",
        ),
    ];
    let mut installed = BTreeMap::new();
    installed.insert("kaenbyou".to_owned(), "1.0".to_owned());
    installed.insert("spook".to_owned(), "1.0".to_owned());
    let jobs = vec![
        Job {
            id: "machinary".to_owned(),
            version: "1.0".to_owned(),
            phase: JobPhase::Downloading { done: 64, total: 100 },
        },
        Job {
            id: "feather".to_owned(),
            version: "1.0".to_owned(),
            phase: JobPhase::Queued,
        },
    ];
    let mut removed = BTreeSet::new();
    removed.insert("withdrawn".to_owned());
    CatalogState {
        url: Some("https://example.invalid/catalog.json".to_owned()),
        phase: Phase::Ready,
        entries,
        installed,
        jobs,
        removed,
        removed_line: Some(crate::locale::format("browse_removed", &[("count", &1)])),
        preview: true,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(id: &str, title: &str, version: &str, creator: &str, tag: &str) -> Entry {
        Entry {
            id: id.to_owned(),
            title: title.to_owned(),
            version: version.to_owned(),
            format: 1,
            url: format!("/files/{id}.iwbz"),
            filename: format!("{id}.iwbz"),
            size: 10,
            content_hash: "0".repeat(64),
            gameplay_hash: "0".repeat(64),
            tags: Some(vec![tag.to_owned()]),
            creators: vec![Creator {
                name: creator.to_owned(),
                role: "author".to_owned(),
            }],
            source: None,
            performance: None,
            port_status: None,
            fidelity: None,
            free_tags: None,
            description: None,
            known_differences: None,
            stars: None,
            release_date: None,
        }
    }

    #[test]
    fn relative_urls_resolve_against_the_catalog() {
        assert_eq!(
            resolve_url("http://127.0.0.1:8080/catalog.json", "/files/ab.iwbz"),
            "http://127.0.0.1:8080/files/ab.iwbz"
        );
        assert_eq!(
            resolve_url("https://example.com/games/catalog.json", "files/ab.iwbz"),
            "https://example.com/games/files/ab.iwbz"
        );
        assert_eq!(
            removals_url("https://example.com/games/catalog.json"),
            "https://example.com/games/removals.json"
        );
        assert_eq!(
            resolve_url("https://example.com/catalog.json", "https://cdn.example/ab.iwbz"),
            "https://cdn.example/ab.iwbz"
        );
    }

    #[test]
    fn search_filters_and_sort() {
        let mut a = entry("a", "Alpha", "1.0", "Ann", "Needle");
        a.port_status = Some("Ranked".to_owned());
        a.release_date = Some("2026-01-01".to_owned());
        let mut b = entry("b", "Beta", "2.0", "Bob", "Trap");
        b.port_status = Some("Beta".to_owned());
        b.release_date = Some("2026-02-01".to_owned());
        let entries = vec![a, b];
        let mut installed = BTreeMap::new();
        installed.insert("a".to_owned(), "1.0".to_owned());

        let filters = Filters::default();
        let rows: Vec<&str> = shown(&entries, &installed, &[], &BTreeSet::new(), "", &filters)
            .iter()
            .map(|e| e.id.as_str())
            .collect();
        assert_eq!(rows, ["b", "a"], "Newest ports first");

        let filters = Filters {
            status: Some("Ranked".to_owned()),
            ..default()
        };
        assert_eq!(
            shown(&entries, &installed, &[], &BTreeSet::new(), "", &filters).len(),
            1
        );

        let filters = Filters {
            installed: InstalledFilter::Installed,
            ..default()
        };
        assert_eq!(
            shown(&entries, &installed, &[], &BTreeSet::new(), "", &filters)[0].id,
            "a"
        );

        let filters = Filters {
            tag: Some("Trap".to_owned()),
            ..default()
        };
        assert_eq!(
            shown(&entries, &installed, &[], &BTreeSet::new(), "", &filters)[0].id,
            "b"
        );

        // Search reads the title, the creator and the tag.
        for query in ["alph", "ann", "needle"] {
            assert_eq!(
                shown(
                    &entries,
                    &installed,
                    &[],
                    &BTreeSet::new(),
                    query,
                    &Filters::default()
                )[0]
                .id,
                "a",
                "{query}"
            );
        }
    }

    #[test]
    fn filters_and_sort_never_use_play_counts() {
        // The catalog has no play count; the status sort orders by what the client knows.
        let a = entry("a", "Alpha", "1.0", "Ann", "Needle");
        let b = entry("b", "Beta", "1.0", "Bob", "Trap");
        let mut installed = BTreeMap::new();
        installed.insert("b".to_owned(), "1.0".to_owned());
        let filters = Filters {
            sort: Sort::Status,
            ..default()
        };
        let entries = [a, b];
        let ids: Vec<&str> = shown(&entries, &installed, &[], &BTreeSet::new(), "", &filters)
            .iter()
            .map(|e| e.id.as_str())
            .collect();
        assert_eq!(ids, ["b", "a"], "installed first, then available");
    }

    #[test]
    fn a_newer_version_offers_an_update() {
        let mut e = entry("a", "Alpha", "1.2", "Ann", "Needle");
        assert_eq!(status(&e, None, None, false), Status::Available);
        assert_eq!(status(&e, Some("1.2"), None, false), Status::Installed);
        assert_eq!(status(&e, Some("1.0"), None, false), Status::Update);
        assert_eq!(status(&e, Some("2.0"), None, false), Status::Installed);
        e.version = "1.0".to_owned();
        let job = Job {
            id: "a".to_owned(),
            version: "1.0".to_owned(),
            phase: JobPhase::Downloading { done: 1, total: 2 },
        };
        assert_eq!(status(&e, None, Some(&job), false), Status::Downloading);
        assert_eq!(status(&e, None, None, true), Status::Removed);
        assert!(newer("1.0.1", "1.0"));
        assert!(!newer("1.0", "1.0.1"));
        assert!(!newer("1.0-rc1", "1.0"));
        assert!(newer("v2", "1.9"));
    }

    #[test]
    fn a_missing_field_is_unknown_and_its_control_unavailable() {
        let entries = [entry("a", "Alpha", "1.0", "Ann", "Needle")];
        assert!(
            !sort_available(Sort::Newest, &entries),
            "no release_date, no newest sort"
        );
        assert!(Filters::statuses(&entries).is_empty());
        assert_eq!(Filters::tags(&entries), ["Needle"]);
        let mut e = entries[0].clone();
        e.release_date = Some("2026-01-01".to_owned());
        assert!(sort_available(Sort::Newest, &[e]));
    }

    #[test]
    fn removals_need_a_valid_signature() {
        use iwbtg_format::removal::{Removal, UnsignedList, verify};

        let signed = iwbtg_format::removal::sign(
            &[7; 32],
            &mut UnsignedList {
                version: 1,
                key_id: "2026-11".to_owned(),
                generated_at: "2026-11-24T12:00:00Z".to_owned(),
                removals: vec![Removal {
                    package_id: "a".to_owned(),
                    reason: "takedown".to_owned(),
                    at: "2026-11-20T00:00:00Z".to_owned(),
                }],
            },
        )
        .expect("sign");
        let list = iwbtg_format::removal::parse(signed.json.as_bytes()).expect("well formed");
        verify(&list, &signed.public_key).expect("the fixture key verifies the list");

        // A changed entry and another key are both refused.
        let tampered = iwbtg_format::removal::parse(signed.json.replace("takedown", "moderation").as_bytes())
            .expect("still well formed");
        assert!(verify(&tampered, &signed.public_key).is_err());
        assert!(verify(&list, &[9; 32]).is_err());
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn scratch(name: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("iwbtg-catalog-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        dir
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn sha256(bytes: &[u8]) -> String {
        use sha2::{Digest, Sha256};
        let mut out = String::with_capacity(64);
        for byte in Sha256::digest(bytes) {
            out.push_str(&format!("{byte:02x}"));
        }
        out
    }

    /// A one-request HTTP server on a loopback port. It answers a `Range: bytes=N-` with 206 and
    /// the rest of `body`, and anything else with 200 and the whole body. Returns the address and
    /// the request text (so the test can check the range that was asked for).
    #[cfg(not(target_arch = "wasm32"))]
    #[allow(clippy::type_complexity, reason = "a one-request server's handles")]
    fn serve(
        body: Vec<u8>,
    ) -> (
        String,
        std::sync::mpsc::Receiver<String>,
        std::thread::JoinHandle<()>,
    ) {
        use std::io::{Read, Write};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("a loopback port");
        let addr = listener.local_addr().expect("the port").to_string();
        let (tx, rx) = std::sync::mpsc::channel();
        let handle = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().expect("one request");
            let mut request = Vec::new();
            let mut buffer = [0u8; 1024];
            loop {
                let read = stream.read(&mut buffer).expect("the request");
                if read == 0 {
                    break;
                }
                request.extend_from_slice(&buffer[..read]);
                if request.windows(4).any(|window| window == b"\r\n\r\n") {
                    break;
                }
            }
            let text = String::from_utf8_lossy(&request).into_owned();
            let start = text
                .to_lowercase()
                .lines()
                .find_map(|line| line.strip_prefix("range: bytes="))
                .and_then(|value| value.strip_suffix('-'))
                .and_then(|value| value.parse::<usize>().ok());
            let (status, payload, range) = match start {
                Some(from) if from <= body.len() => (
                    206,
                    body[from..].to_vec(),
                    format!(
                        "Content-Range: bytes {from}-{}/{}\r\n",
                        body.len().saturating_sub(1),
                        body.len()
                    ),
                ),
                _ => (200, body.clone(), String::new()),
            };
            let mut response = format!(
                "HTTP/1.1 {status} OK\r\nContent-Length: {}\r\n{range}Connection: close\r\n\r\n",
                payload.len()
            )
            .into_bytes();
            response.extend_from_slice(&payload);
            stream.write_all(&response).expect("the answer");
            stream.flush().expect("the answer");
            let _ = tx.send(text);
        });
        (addr, rx, handle)
    }

    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn a_partial_file_resumes_at_its_length() {
        let body = b"an iwbz the server serves in pieces".to_vec();
        let (addr, request, handle) = serve(body.clone());
        let dir = scratch("resume");
        let library = dir.join("library");
        std::fs::create_dir_all(&library).expect("the library");
        // Five bytes of the package are already there.
        std::fs::write(library.join("a.part"), &body[..5]).expect("the part");

        let mut item = entry("a", "Alpha", "1.0", "Ann", "Needle");
        item.size = body.len() as u64;
        item.content_hash = sha256(&body);
        let (tx, _rx) = std::sync::mpsc::channel();
        let url = format!("http://{addr}/catalog.json");
        crate::catalog::worker::download_to(&library, &item, &url, &tx).expect("the download");
        handle.join().expect("the server");
        assert!(
            request
                .recv()
                .expect("the request")
                .to_lowercase()
                .contains("range: bytes=5-"),
            "the request asked for the rest"
        );
        assert_eq!(std::fs::read(library.join("a.iwbz")).expect("the package"), body);
        assert!(!library.join("a.part").exists(), "the part became the package");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn a_bad_hash_is_deleted_and_not_installed() {
        let body = b"bytes that do not match their hash".to_vec();
        let (addr, _request, handle) = serve(body.clone());
        let dir = scratch("bad-hash");
        let library = dir.join("library");
        std::fs::create_dir_all(&library).expect("the library");

        let mut item = entry("a", "Alpha", "1.0", "Ann", "Needle");
        item.size = body.len() as u64;
        item.content_hash = "0".repeat(64);
        let (tx, _rx) = std::sync::mpsc::channel();
        let url = format!("http://{addr}/catalog.json");
        let error = crate::catalog::worker::download_to(&library, &item, &url, &tx)
            .expect_err("the hash does not match");
        handle.join().expect("the server");
        assert!(error.contains("hash"), "{error}");
        assert!(!library.join("a.part").exists(), "the bad part is deleted");
        assert!(!library.join("a.iwbz").exists(), "nothing was installed");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn a_valid_removal_list_deletes_the_library_copy() {
        use iwbtg_format::removal::{Removal, UnsignedList};

        let dir = scratch("removals");
        let library = dir.join("library");
        std::fs::create_dir_all(&library).expect("the library");
        let signed = iwbtg_format::removal::sign(
            &[7; 32],
            &mut UnsignedList {
                version: 1,
                key_id: "2026-11".to_owned(),
                generated_at: "2026-11-24T12:00:00Z".to_owned(),
                removals: vec![Removal {
                    package_id: "a".to_owned(),
                    reason: "takedown".to_owned(),
                    at: "2026-11-20T00:00:00Z".to_owned(),
                }],
            },
        )
        .expect("sign");

        std::fs::write(library.join("a.iwbz"), b"a").expect("a");
        std::fs::write(library.join("b.iwbz"), b"b").expect("b");
        let ids = apply_removals_in(&dir, signed.json.as_bytes(), Some(signed.public_key), None)
            .expect("a valid list");
        assert_eq!(ids, ["a"]);
        assert!(!library.join("a.iwbz").exists(), "the removed game is gone");
        assert!(library.join("b.iwbz").exists(), "the other game stays");

        // Another key verifies nothing and deletes nothing.
        std::fs::write(library.join("a.iwbz"), b"a").expect("a");
        assert!(
            apply_removals_in(&dir, signed.json.as_bytes(), Some([9; 32]), None).is_err(),
            "a bad key is refused"
        );
        assert!(library.join("a.iwbz").exists(), "nothing was deleted");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
