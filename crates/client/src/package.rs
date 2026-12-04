//! Loading a package folder or `.iwbz` file for the client: files, engine pack, the game
//! definition and the sprite images. No Bevy in here, so it is tested like any other code.

use std::collections::HashMap;
use std::path::Path;
use std::sync::Arc;

use iwbtg_format::load::load_report;
use iwbtg_format::text::TextCatalog;
use iwbtg_format::{LoadMode, PackageFiles};
use iwbtg_sim::def::GameDef;

use crate::settings::Language;

/// Why a package did not open.
#[derive(Debug, thiserror::Error)]
pub enum OpenError {
    /// A file could not be read.
    #[error("{0}")]
    Files(String),
    /// The package has errors; one line each, with file, line and column.
    #[error("the package has errors:\n{}", .0.join("\n"))]
    Invalid(Vec<String>),
}

/// An opened package.
pub struct Package {
    /// Every file, with the engine pack bundled. Shared behind an [`Arc`]: the run's readers
    /// (room art, the HUD, the results, the backdrop) clone this handle, not the bytes.
    pub files: Arc<PackageFiles>,
    /// The loaded game.
    pub def: Arc<GameDef>,
    /// The package's `gameplay_hash`, for the replay header (`replays.rs`).
    pub gameplay_hash: [u8; 32],
    /// The package's `sounds/<id>.ogg` and `music/<id>.ogg` by sound name, as shared handles.
    /// Built once here; each run's `audio::Sounds` clones the handles instead of copying every
    /// OGG (`crates/format` owns the `Vec<u8>`, so one copy at open is what `Arc<[u8]>` needs).
    pub sound_bytes: HashMap<String, Arc<[u8]>>,
    /// The package's language packs (`text/<code>.toml`), for the text the sim emits.
    pub text: TextCatalog,
}

impl Package {
    /// The text to show for a string the sim emitted: the pack entry for `language`, or the
    /// original when the pack is missing, the language has no pack, or the entry is absent.
    pub fn spoken<'a>(&'a self, language: Language, original: &'a str) -> &'a str {
        self.text.get(language.code(), original).unwrap_or(original)
    }
}

/// One decoded sprite strip.
pub struct SpriteImage {
    /// Strip width and height in pixels.
    pub size: (u32, u32),
    /// RGBA8 pixels, row by row.
    pub rgba: Vec<u8>,
}

/// The package command-line arguments.
#[derive(clap::Args, Debug, Default)]
pub struct PackageArgs {
    /// Package folder (a folder with a game.toml) or `.iwbz` file. Omit it to open the main menu
    /// on the folder beside the client; `--select` picks another folder. Not used with
    /// `--ui-gallery`, `--controls`, `--bind` or `--show-bindings`.
    pub package: Option<std::path::PathBuf>,
    /// Load converter output: unmapped script kinds become inert.
    #[arg(long)]
    pub trace_mode: bool,
}

/// The package's place in the module list (main.rs): its flags, and the "nothing to play" check
/// once the standalone modes have had their turn.
pub struct Registration;

impl crate::registration::ClientModule for Registration {
    type Args = PackageArgs;

    fn standalone(_args: &PackageArgs, startup: &crate::registration::Startup) -> Option<Result<(), String>> {
        // Without a package, a `--select` library, or a standalone mode there is nothing to
        // play. A bare launch fills in the folder beside the client in `main.rs` (#1606), so
        // this only catches a launch where that lookup failed.
        (startup.package.is_none() && startup.library.is_none()).then_some(Ok(()))
    }
}

/// Opens the package at `dir` and loads it. A folder is read and gets its engine pack bundled
/// from `../_engines`; an `.iwbz` file (docs/format/iwbz.md) is read through a seek reader,
/// refusing anything a package may not hold, and already carries its pack. `trace_mode` is for
/// research converter output.
pub fn open(dir: &Path, trace_mode: bool) -> Result<Package, OpenError> {
    if is_iwbz(dir) {
        let file =
            std::fs::File::open(dir).map_err(|e| OpenError::Files(format!("{}: {e}", dir.display())))?;
        return open_iwbz(file, trace_mode, &dir.display());
    }
    let mut files =
        PackageFiles::load_dir(dir).map_err(|e| OpenError::Files(format!("{}: {e}", dir.display())))?;
    iwbtg_format::engine_pack::bundle_sibling(dir, &mut files)
        .map_err(|e| OpenError::Files(format!("{}: {e}", dir.display())))?;
    from_files(files, trace_mode)
}

/// Reads an `.iwbz` from any `Read + Seek` source, the way [`open`] does from a `File`: a seek
/// reader loads the entries without ever holding the compressed archive (#1629).
fn open_iwbz<R: std::io::Read + std::io::Seek>(
    source: R,
    trace_mode: bool,
    name: &dyn std::fmt::Display,
) -> Result<Package, OpenError> {
    let files = iwbtg_format::iwbz::Archive::open(source)
        .and_then(|mut archive| archive.read_all())
        .map_err(|e| OpenError::Files(format!("{name}: {e}")))?;
    from_files(files, trace_mode)
}

/// Loads a package from an `.iwbz` already in memory: the browser fetches one over HTTP
/// (docs/ARCHITECTURE.md). `source` names it in messages, a path or the page's URL.
#[cfg_attr(not(all(target_arch = "wasm32", target_os = "unknown")), allow(dead_code))]
pub fn from_iwbz_bytes(
    bytes: &[u8],
    trace_mode: bool,
    source: &dyn std::fmt::Display,
) -> Result<Package, OpenError> {
    let files = unpack_iwbz(bytes).map_err(|e| OpenError::Files(format!("{source}: {e}")))?;
    from_files(files, trace_mode)
}

/// Unpacks an `.iwbz` already in memory, refusing one over the archive limit. [`from_iwbz_bytes`]
/// adds the game definition; the browser times the two steps apart for its startup measurement
/// (#1489, `crates/client/web/measure_startup.py`). Native opens use a `File` and `Archive`.
#[cfg_attr(not(all(target_arch = "wasm32", target_os = "unknown")), allow(dead_code))]
pub fn unpack_iwbz(bytes: &[u8]) -> Result<PackageFiles, String> {
    use iwbtg_format::iwbz;
    if bytes.len() as u64 > iwbz::MAX_ARCHIVE_BYTES {
        return Err(format!("over {} bytes", iwbz::MAX_ARCHIVE_BYTES));
    }
    iwbz::unpack(bytes).map_err(|e| e.to_string())
}

/// Builds a package from files already in memory: the game definition and its `gameplay_hash`.
/// [`open`] reads them from a folder or `.iwbz`; the browser from its `fetch`.
pub fn from_files(files: PackageFiles, trace_mode: bool) -> Result<Package, OpenError> {
    let mode = if trace_mode {
        LoadMode::Trace {
            unmapped_kinds_inert: true,
        }
    } else {
        LoadMode::Strict
    };
    // `load_game` plus the hash, which a load with an error does not have.
    let report = load_report(&files, mode);
    let (Some(def), Some(gameplay_hash)) = (report.def, report.gameplay_hash) else {
        return Err(OpenError::Invalid(
            report.diagnostics.iter().map(ToString::to_string).collect(),
        ));
    };
    // One pass over the sound files when the package opens; a run only clones the handles.
    let sound_bytes = crate::audio::sound_bytes(&files);
    // A malformed pack is a load error (`check`), so a pack that reaches here parses; a parse
    // that somehow fails leaves the original text showing.
    let text = TextCatalog::load(&files).unwrap_or_default();
    Ok(Package {
        files: Arc::new(files),
        def: Arc::new(def),
        gameplay_hash,
        sound_bytes,
        text,
    })
}

/// True when `path` is an `.iwbz` file (by its extension) rather than a package folder.
pub fn is_iwbz(path: &Path) -> bool {
    path.extension()
        .is_some_and(|e| e.eq_ignore_ascii_case(iwbtg_format::iwbz::EXTENSION))
        && !path.is_dir()
}

/// Reads what a game-select preview draws from an `.iwbz` (#1022): `game.toml`, the key art
/// images, the first ranked room and the background images its art uses, and the `cherry`
/// sprite. Nothing else is read, and the archive is seeked rather than loaded whole (#1591), so
/// a large package lists without decoding its assets; [`open`] still validates the whole
/// package when the game starts.
pub fn read_iwbz(path: &Path) -> Result<PackageFiles, OpenError> {
    use iwbtg_format::iwbz;
    let err = |e: String| OpenError::Files(format!("{}: {e}", path.display()));
    let file = std::fs::File::open(path).map_err(|e| err(e.to_string()))?;
    let mut archive = iwbz::Archive::open(file).map_err(|e| err(e.to_string()))?;
    preview_from_iwbz(&mut archive).map_err(|e| err(e.to_string()))
}

/// The manifest only, for game select's first pass (#1593): a folder's `game.toml`, or an
/// archive's through the seek-based reader. No art or room data is read, so a large library
/// lists from its metadata before any preview is built.
pub fn read_manifest(path: &Path) -> Result<PackageFiles, OpenError> {
    if is_iwbz(path) {
        let err = |e: String| OpenError::Files(format!("{}: {e}", path.display()));
        let file = std::fs::File::open(path).map_err(|e| err(e.to_string()))?;
        let mut archive = iwbtg_format::iwbz::Archive::open(file).map_err(|e| err(e.to_string()))?;
        return archive
            .read_selected(|name| name == "game.toml")
            .map_err(|e| err(e.to_string()));
    }
    let mut files = PackageFiles::new();
    let bytes = std::fs::read(path.join("game.toml"))
        .map_err(|e| OpenError::Files(format!("{}: {e}", path.display())))?;
    let _ = files.insert("game.toml", bytes);
    Ok(files)
}

/// The selective reads behind [`read_iwbz`]: the manifest, then the files its key art, first
/// ranked room and cherry need, then the background images that room's art names. A manifest
/// that does not parse leaves only `game.toml`, which the caller treats as unreadable. The
/// directory is checked once by [`iwbtg_format::iwbz::Archive::open`]; each pass reads only the
/// entries it needs.
fn preview_from_iwbz<R: std::io::Read + std::io::Seek>(
    archive: &mut iwbtg_format::iwbz::Archive<R>,
) -> Result<PackageFiles, iwbtg_format::iwbz::IwbzError> {
    use std::collections::BTreeSet;

    let mut files = archive.read_selected(|name| name == "game.toml")?;
    let Some(manifest) = files
        .get("game.toml")
        .and_then(|b| std::str::from_utf8(b).ok())
        .and_then(|t| iwbtg_format::Manifest::parse(t).ok())
    else {
        return Ok(files);
    };
    let room = iwbtg_format::key_art::first_ranked_room(&manifest);
    let mut wanted: BTreeSet<String> = ["game.toml", "sprites/cherry.toml", "sprites/cherry.png"]
        .into_iter()
        .map(str::to_owned)
        .collect();
    if let Some(section) = &manifest.key_art {
        wanted.extend(
            section
                .image
                .iter()
                .chain(section.maps.values())
                .map(|path| path.get_ref().clone()),
        );
    }
    wanted.insert(format!("rooms/{room}.toml"));
    files = archive.read_selected(|name| wanted.contains(name))?;
    if let Ok(art) = iwbtg_format::art::load_room_art(&files, room) {
        let before = wanted.len();
        wanted.extend(
            art.backgrounds
                .iter()
                .filter(|b| !b.foreground)
                .map(|b| format!("backgrounds/{}.png", b.image)),
        );
        if wanted.len() > before {
            files = archive.read_selected(|name| wanted.contains(name))?;
        }
    }
    Ok(files)
}

/// The image of every sprite of the game, in `SpriteId` order. A sprite without a picture (no
/// frames) or with an undecodable one is `None`.
pub fn sprite_images(files: &PackageFiles) -> Vec<Option<SpriteImage>> {
    iwbtg_format::sprites::sprite_pngs(files)
        .iter()
        .map(|(_, path)| files.get(path).and_then(decode_png))
        .collect()
}

pub fn decode_png(bytes: &[u8]) -> Option<SpriteImage> {
    let mut decoder = png::Decoder::new(std::io::Cursor::new(bytes));
    decoder.set_transformations(png::Transformations::EXPAND | png::Transformations::STRIP_16);
    let mut reader = decoder.read_info().ok()?;
    let mut buf = vec![0; reader.output_buffer_size()?];
    let info = reader.next_frame(&mut buf).ok()?;
    let px = &buf[..info.buffer_size()];
    let rgba = match info.color_type {
        png::ColorType::Rgba => px.to_vec(),
        png::ColorType::Rgb => px
            .as_chunks::<3>()
            .0
            .iter()
            .flat_map(|c| [c[0], c[1], c[2], 255])
            .collect(),
        png::ColorType::GrayscaleAlpha => px
            .as_chunks::<2>()
            .0
            .iter()
            .flat_map(|c| [c[0], c[0], c[0], c[1]])
            .collect(),
        png::ColorType::Grayscale => px.iter().flat_map(|&g| [g, g, g, 255]).collect(),
        png::ColorType::Indexed => return None,
    };
    Some(SpriteImage {
        size: (info.width, info.height),
        rgba,
    })
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;
    use std::io::{Cursor, Read, Seek, SeekFrom};
    use std::rc::Rc;

    use super::*;

    fn golden() -> std::path::PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../sim/tests/golden/one_room.pkg")
    }

    #[test]
    fn the_golden_package_opens() {
        let p = open(&golden(), false).unwrap();
        assert!(p.def.room(p.def.start_room).is_some());
        assert_eq!(sprite_images(&p.files).len(), p.def.sprites.len());
    }

    #[test]
    fn a_language_pack_translates_spoken_text_and_falls_back() {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/text.pkg");
        let p = open(&dir, false).unwrap();
        assert_eq!(p.spoken(Language::En, "ようこそ"), "Welcome");
        assert_eq!(p.spoken(Language::Ja, "ようこそ"), "ようこそ");
        assert_eq!(p.spoken(Language::En, "not in the pack"), "not in the pack");
    }

    #[test]
    fn the_demo_package_opens_and_every_sprite_decodes() {
        let demo = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/input.pkg");
        let p = open(&demo, false).unwrap();
        let images = sprite_images(&p.files);
        assert_eq!(images.len(), p.def.sprites.len());
        assert!(images.iter().all(Option::is_some));
    }

    #[test]
    fn an_iwbz_opens_like_its_folder_and_a_bad_one_is_refused() {
        let dir = std::env::temp_dir().join(format!("iwbtg-client-iwbz-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let demo = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/clear.pkg");
        let folder = open(&demo, false).unwrap();
        let file = dir.join("demo.IWBZ");
        std::fs::write(&file, iwbtg_format::iwbz::pack(&folder.files).unwrap()).unwrap();
        let packed = open(&file, false).unwrap();
        assert_eq!(packed.gameplay_hash, folder.gameplay_hash);
        assert_eq!(packed.files.content_hash(), folder.files.content_hash());
        let bad = dir.join("bad.iwbz");
        std::fs::write(&bad, b"PK not really").unwrap();
        assert!(matches!(open(&bad, false), Err(OpenError::Files(_))));
        std::fs::remove_dir_all(&dir).ok();
    }

    /// A source that records the largest single read it is asked for.
    struct LargestRead {
        inner: Cursor<Vec<u8>>,
        largest: Rc<Cell<usize>>,
    }

    impl Read for LargestRead {
        fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
            self.largest.set(self.largest.get().max(buf.len()));
            self.inner.read(buf)
        }
    }

    impl Seek for LargestRead {
        fn seek(&mut self, pos: SeekFrom) -> std::io::Result<u64> {
            self.inner.seek(pos)
        }
    }

    /// #1629: opening a native `.iwbz` never asks for the whole archive in one read, so it is
    /// never held beside the unpacked files. The old `fs::read` path asked for all of it.
    #[test]
    fn opening_an_iwbz_does_not_read_the_archive_whole() {
        let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/clear.pkg");
        let mut files = PackageFiles::load_dir(&folder).unwrap();
        // Incompressible, so the packer stores it and the archive carries the bytes.
        let mut big = vec![0u8; 16 * 1024 * 1024];
        big[..8].copy_from_slice(b"\x89PNG\r\n\x1a\n");
        let mut x = 0x1234_5678u32;
        for byte in &mut big[8..] {
            x = x.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            *byte = (x >> 24) as u8;
        }
        files.insert("art/big.png", big).unwrap();
        let largest_file = files.iter().map(|(_, b)| b.len()).max().unwrap();
        let archive = iwbtg_format::iwbz::pack(&files).unwrap();
        assert!(
            archive.len() > largest_file,
            "a whole-archive read is distinguishable from one entry"
        );

        let largest = Rc::new(Cell::new(0));
        let source = LargestRead {
            inner: Cursor::new(archive),
            largest: Rc::clone(&largest),
        };
        let pkg = open_iwbz(source, false, &"clear.iwbz").unwrap();
        assert_eq!(pkg.files.content_hash(), files.content_hash());
        let read = largest.get();
        assert!(
            read <= largest_file,
            "one read asked for {read} bytes; the biggest file is {largest_file}"
        );
    }

    #[test]
    fn an_iwbz_preview_reads_the_key_art_and_room_but_not_the_sprites() {
        let dir = std::env::temp_dir().join(format!("iwbtg-client-preview-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/maps.pkg");
        let full = open(&folder, false).unwrap();
        let file = dir.join("maps.iwbz");
        std::fs::write(&file, iwbtg_format::iwbz::pack(&full.files).unwrap()).unwrap();
        let preview = read_iwbz(&file).unwrap();
        assert!(preview.contains("game.toml"));
        assert!(preview.contains("art/key.png"), "the key art is read");
        assert!(
            preview.contains("rooms/goal.toml"),
            "the first ranked room is read (the fixture's ranked start, #43)"
        );
        assert!(!preview.contains("sprites/kid.png"), "unrelated assets are not");
        assert!(preview.len() < full.files.len());
        let text = std::str::from_utf8(preview.get("game.toml").unwrap()).unwrap();
        let manifest = iwbtg_format::Manifest::parse(text).unwrap();
        assert_eq!(
            iwbtg_format::key_art::resolve(&preview, &manifest, None),
            iwbtg_format::key_art::resolve(&full.files, &manifest, None),
            "the preview resolves the same key art as the full package"
        );
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn an_iwbz_preview_reads_the_first_room_backgrounds() {
        let dir = std::env::temp_dir().join(format!("iwbtg-client-preview-bg-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/rooms.pkg");
        let full = open(&folder, false).unwrap();
        let file = dir.join("rooms.iwbz");
        std::fs::write(&file, iwbtg_format::iwbz::pack(&full.files).unwrap()).unwrap();
        let preview = read_iwbz(&file).unwrap();
        assert!(
            preview.contains("rooms/stage.toml"),
            "the first ranked room is read"
        );
        for background in ["sky", "clouds", "hills"] {
            assert!(
                preview.contains(&format!("backgrounds/{background}.png")),
                "the {background} background is read"
            );
        }
        assert!(!preview.contains("music/theme.ogg"), "music is not");
        assert!(!preview.contains("rooms/hall.toml"), "other rooms are not");
        let text = std::str::from_utf8(preview.get("game.toml").unwrap()).unwrap();
        let manifest = iwbtg_format::Manifest::parse(text).unwrap();
        let art = iwbtg_format::key_art::resolve(&preview, &manifest, None);
        assert_eq!(
            art,
            iwbtg_format::key_art::resolve(&full.files, &manifest, None),
            "the preview resolves the same room-background key art"
        );
        assert!(matches!(art, iwbtg_format::key_art::KeyArt::RoomBackground(_)));
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn fetched_iwbz_bytes_load_like_the_file() {
        let demo = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/clear.pkg");
        let folder = open(&demo, false).unwrap();
        let bytes = iwbtg_format::iwbz::pack(&folder.files).unwrap();
        let fetched = from_iwbz_bytes(&bytes, false, &"demo.iwbz").unwrap();
        assert_eq!(fetched.gameplay_hash, folder.gameplay_hash);
        assert_eq!(fetched.files.content_hash(), folder.files.content_hash());
        assert!(matches!(
            from_iwbz_bytes(b"PK not really", false, &"bad.iwbz"),
            Err(OpenError::Files(_))
        ));
    }

    #[test]
    fn a_missing_folder_is_an_error() {
        assert!(matches!(
            open(Path::new("no/such/package"), false),
            Err(OpenError::Files(_))
        ));
    }

    #[test]
    fn a_broken_package_lists_its_errors() {
        let dir = std::env::temp_dir().join(format!("iwbtg-client-bad-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("game.toml"), "id = \"x\"\n").unwrap();
        let Err(OpenError::Invalid(lines)) = open(&dir, false) else {
            panic!("expected errors");
        };
        assert!(lines.iter().any(|l| l.contains("game.toml")), "{lines:?}");
        std::fs::remove_dir_all(&dir).ok();
    }
}
