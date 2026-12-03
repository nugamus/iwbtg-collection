//! Developer mode's command-line flags (#1204).
//!
//! `lib.rs::run` resolves the value once from these flags, then `[developer] enabled`, then the
//! `dev` feature, and carries it in `Startup`; every developer surface reads only that value.
//! There is no executable-path, file-name or working-directory check: a copied or renamed
//! executable behaves the same (docs/ARCHITECTURE.md, Client, Start).

/// `--dev` / `--no-dev`.
#[derive(clap::Args, Debug, Default)]
pub struct DeveloperArgs {
    /// Developer mode on for this run (overrides the setting and the build default).
    #[arg(long, conflicts_with = "no_dev")]
    pub dev: bool,
    /// Developer mode off for this run.
    #[arg(long = "no-dev")]
    pub no_dev: bool,
}

impl DeveloperArgs {
    /// What the flags say, or `None` when neither was given.
    pub fn explicit(&self) -> Option<bool> {
        if self.dev {
            Some(true)
        } else if self.no_dev {
            Some(false)
        } else {
            None
        }
    }
}

/// Developer mode's place in the module list: its flags, no plugin.
pub struct Registration;

impl crate::registration::ClientModule for Registration {
    type Args = DeveloperArgs;
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The only files allowed to read the executable's path or the working folder (#1204): the
    /// double-click launch, the scene browser re-exec and root, the updater replacing the binary,
    /// and the CLI finding its cases folder. None gates debug behavior.
    const ALLOWED: [&str; 4] = [
        "client/src/lib.rs",
        "client/src/scene_browser.rs",
        "client/src/updater/install.rs",
        "tools/src/main.rs",
    ];

    /// A path-based debug gate must not return: no other source names `current_exe`,
    /// `current_dir` or `args_os()`.
    #[test]
    fn no_executable_path_debug_gate_can_return() {
        let crates = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .expect("crates folder");
        let mut sources = Vec::new();
        for name in ["client", "tools"] {
            walk(&crates.join(name).join("src"), &mut sources);
        }
        let mut bad = Vec::new();
        for path in sources {
            let rel = path
                .strip_prefix(crates)
                .expect("below crates")
                .to_string_lossy()
                .replace('\\', "/");
            // This file holds the names it searches for.
            if rel.ends_with("developer.rs") {
                continue;
            }
            let text = std::fs::read_to_string(&path).expect("readable source");
            let path_check = ["current_exe", "current_dir", "args_os"]
                .iter()
                .any(|name| text.contains(name));
            if path_check && !ALLOWED.contains(&rel.as_str()) {
                bad.push(rel);
            }
        }
        assert!(bad.is_empty(), "path-based source outside the allowlist: {bad:?}");
    }

    fn walk(dir: &std::path::Path, out: &mut Vec<std::path::PathBuf>) {
        for entry in std::fs::read_dir(dir).expect("readable folder") {
            let path = entry.expect("readable entry").path();
            if path.is_dir() {
                walk(&path, out);
            } else if path.extension().is_some_and(|e| e == "rs") {
                out.push(path);
            }
        }
    }

    #[test]
    fn the_flags_are_explicit_only_when_given() {
        assert_eq!(DeveloperArgs::default().explicit(), None);
        assert_eq!(
            DeveloperArgs {
                dev: true,
                no_dev: false
            }
            .explicit(),
            Some(true)
        );
        assert_eq!(
            DeveloperArgs {
                dev: false,
                no_dev: true
            }
            .explicit(),
            Some(false)
        );
    }
}
