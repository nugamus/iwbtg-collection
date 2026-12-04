//! `iwbtg pkg pack` and `iwbtg pkg unpack`: the `.iwbz` package file (docs/format/iwbz.md, #36).

use std::path::{Path, PathBuf};

use iwbtg_format::iwbz;

use crate::trace_cmd::{ToolError, load_package};

/// `iwbtg pkg pack <dir> [-o <file>] [--trace-mode]`: checks the package (with its engine pack
/// bundled), then writes `<id>.iwbz` (or `out`) and prints its path, size and both hashes. A
/// package with errors prints them and writes nothing (`Ok(false)`).
pub fn pack_main(dir: &Path, out: Option<&Path>, trace_mode: bool) -> Result<bool, ToolError> {
    let files = load_package(dir)?;
    let folder = folder_name(dir);
    let (gameplay, content, _) = match iwbtg_format::pkg_cmd::hashes(&files, folder.as_deref(), trace_mode) {
        Ok(h) => h,
        Err(errors) => {
            for e in &errors {
                println!("{e}");
            }
            println!("FAILED: the package has {} errors; nothing written", errors.len());
            return Ok(false);
        }
    };
    let bytes = iwbz::pack(&files).map_err(|e| ToolError::Message(format!("{}: {e}", dir.display())))?;
    let out = match out {
        Some(o) => o.to_path_buf(),
        None => PathBuf::from(format!("{}.{}", package_id(&files)?, iwbz::EXTENSION)),
    };
    std::fs::write(&out, &bytes).map_err(|e| ToolError::Message(format!("{}: {e}", out.display())))?;
    println!(
        "wrote {} ({} files, {} bytes)",
        out.display(),
        files.iter().filter(|(p, _)| !p.starts_with("tests/")).count(),
        bytes.len()
    );
    println!("gameplay_hash: {gameplay}");
    println!("content_hash: {content}");
    Ok(true)
}

/// Reads and unpacks an `.iwbz` file, refusing one over the size limit before reading it.
pub fn read_iwbz(file: &Path) -> Result<iwbtg_format::PackageFiles, ToolError> {
    let err = |e: String| ToolError::Message(format!("{}: {e}", file.display()));
    let len = std::fs::metadata(file).map_err(|e| err(e.to_string()))?.len();
    if len > iwbz::MAX_ARCHIVE_BYTES {
        return Err(err(format!("over {} bytes", iwbz::MAX_ARCHIVE_BYTES)));
    }
    let bytes = std::fs::read(file).map_err(|e| err(e.to_string()))?;
    iwbz::unpack(&bytes).map_err(|e| err(e.to_string()))
}

/// True when `path` names an `.iwbz` file rather than a package folder.
pub fn is_iwbz(path: &Path) -> bool {
    path.extension()
        .is_some_and(|e| e.eq_ignore_ascii_case(iwbz::EXTENSION))
        && path.is_file()
}

/// The basename a package folder must have (its manifest `id`, #1797), or `None` for an `.iwbz`,
/// which carries no folder name. Canonicalized first, like `engine_pack::bundle_sibling`, so `.`
/// and a trailing separator name the real folder.
pub fn folder_name(path: &Path) -> Option<String> {
    if is_iwbz(path) {
        return None;
    }
    let root = std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    root.file_name().map(|name| name.to_string_lossy().into_owned())
}

fn package_id(files: &iwbtg_format::PackageFiles) -> Result<String, ToolError> {
    files
        .get("game.toml")
        .and_then(|b| std::str::from_utf8(b).ok())
        .and_then(|t| t.parse::<toml::Table>().ok())
        .and_then(|t| t.get("id").and_then(|v| v.as_str().map(str::to_owned)))
        .ok_or_else(|| ToolError::Message("game.toml has no `id`; give the file name with -o".into()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture() -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../client/tests/fixtures/clear.pkg")
    }

    fn copy_dir(from: &Path, to: &Path) {
        std::fs::create_dir_all(to).unwrap();
        for entry in std::fs::read_dir(from).unwrap() {
            let entry = entry.unwrap();
            let target = to.join(entry.file_name());
            if entry.file_type().unwrap().is_dir() {
                copy_dir(&entry.path(), &target);
            } else {
                std::fs::copy(entry.path(), target).unwrap();
            }
        }
    }

    #[test]
    fn a_packed_file_loads_as_the_same_package() {
        let root = std::env::temp_dir().join(format!("iwbtg-pack-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let demo = root.join("demo_clear");
        copy_dir(&fixture(), &demo);
        let file = root.join("demo.iwbz");
        assert!(pack_main(&demo, Some(&file), false).unwrap());
        let a = load_package(&demo).unwrap();
        let b = load_package(&file).unwrap();
        assert_eq!(a.content_hash(), b.content_hash());
        std::fs::remove_dir_all(&root).ok();
    }

    /// #1797: a folder not named after the manifest `id` is refused before anything is written;
    /// the same files under the right name pack, and the `.iwbz` loads because it has no folder
    /// name to compare.
    #[test]
    fn a_misnamed_folder_is_refused() {
        let root = std::env::temp_dir().join(format!("iwbtg-pack-name-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let renamed = root.join("renamed");
        copy_dir(&fixture(), &renamed);
        let file = root.join("demo.iwbz");
        assert!(!pack_main(&renamed, Some(&file), false).unwrap());
        assert!(!file.exists(), "nothing is written for a refused package");

        let demo = root.join("demo_clear");
        copy_dir(&fixture(), &demo);
        assert!(pack_main(&demo, Some(&file), false).unwrap());
        assert!(load_package(&file).is_ok());
        std::fs::remove_dir_all(&root).ok();
    }
}
