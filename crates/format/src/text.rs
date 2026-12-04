//! Language packs: `text/<code>.toml` (docs/format/text.md).
//!
//! A pack maps the text the sim emits, byte for byte, to a translation for one language. The
//! file stem is the language code; a pack is not gameplay data, so it stays outside
//! `gameplay_hash` and inside `content_hash` (docs/format/versioning.md). The loader reads packs
//! in both formats; only the schema is v1.

use std::collections::BTreeMap;

use serde::Deserialize;
use toml::Spanned;

use crate::diag::Diagnostic;
use crate::files::PackageFiles;
use crate::ids::check_id;

/// UTF-8 byte order mark, dropped before parsing like everywhere else in the loader.
const UTF8_BOM: &[u8] = b"\xEF\xBB\xBF";

/// The package folder that holds language packs.
pub const DIR: &str = "text/";

/// One `text/<code>.toml`, as written.
#[derive(Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct TextFile {
    /// Entries, one per emitted string.
    #[serde(rename = "string", default)]
    pub string: Vec<TextEntry>,
}

/// One translated string.
#[derive(Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct TextEntry {
    /// The string the sim emits, exactly, as the lookup key.
    #[cfg_attr(feature = "schema", schemars(with = "String"))]
    pub source: Spanned<String>,
    /// The translation.
    #[cfg_attr(feature = "schema", schemars(with = "String"))]
    pub text: Spanned<String>,
    /// For the translator; never shown.
    pub context: Option<String>,
}

/// Every language pack in a package: language code → source → translation.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TextCatalog(BTreeMap<String, BTreeMap<String, String>>);

impl TextCatalog {
    /// The translation of `source` in `code`, or `None` when the pack or the entry is missing.
    /// The lookup is exact: a string built at run time stays the original.
    pub fn get(&self, code: &str, source: &str) -> Option<&str> {
        self.0.get(code)?.get(source).map(String::as_str)
    }

    /// Reads and validates every `text/<code>.toml`. `Err` carries the diagnostics; a package
    /// with a malformed pack is refused (docs/format/validation.md, step 1).
    pub fn load(files: &PackageFiles) -> Result<Self, Vec<Diagnostic>> {
        let mut diags = Vec::new();
        let mut packs = BTreeMap::new();
        for (path, bytes) in files.iter() {
            let Some(rest) = path.strip_prefix(DIR) else {
                continue;
            };
            let Some(code) = rest.strip_suffix(".toml") else {
                diags.push(Diagnostic::file_error(
                    path,
                    "a language pack is `text/<code>.toml`",
                ));
                continue;
            };
            if let Err(e) = check_id(code) {
                diags.push(Diagnostic::file_error(
                    path,
                    format!("the language pack's file stem is its language code: {e}"),
                ));
                continue;
            }
            let bytes = bytes.strip_prefix(UTF8_BOM).unwrap_or(bytes);
            let Ok(text) = std::str::from_utf8(bytes) else {
                diags.push(Diagnostic::file_error(path, "file is not valid UTF-8"));
                continue;
            };
            let file = match toml::from_str::<TextFile>(text) {
                Ok(file) => file,
                Err(e) => {
                    diags.push(Diagnostic::error_at(
                        path,
                        text,
                        e.span().map_or(0, |s| s.start),
                        e.message().to_owned(),
                    ));
                    continue;
                }
            };
            let mut entries = BTreeMap::new();
            for entry in &file.string {
                let source = entry.source.get_ref();
                let span = entry.source.span();
                if source.is_empty() {
                    diags.push(Diagnostic::error_at(path, text, span.start, "`source` is empty"));
                } else if entries.get(source).is_some() {
                    diags.push(Diagnostic::error_at(
                        path,
                        text,
                        span.start,
                        format!("`source` `{source}` appears twice; keep one entry per source"),
                    ));
                } else if entry.text.get_ref().is_empty() {
                    diags.push(Diagnostic::error_at(
                        path,
                        text,
                        entry.text.span().start,
                        "`text` is empty",
                    ));
                } else {
                    entries.insert(source.to_owned(), entry.text.get_ref().clone());
                }
            }
            packs.insert(code.to_owned(), entries);
        }
        if diags.iter().any(Diagnostic::is_error) {
            Err(diags)
        } else {
            Ok(Self(packs))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn catalog(text: &str) -> Result<TextCatalog, Vec<Diagnostic>> {
        let mut files = PackageFiles::new();
        files.insert("text/en.toml", text.as_bytes().to_vec()).unwrap();
        TextCatalog::load(&files)
    }

    #[test]
    fn a_valid_pack_is_read() {
        let c = catalog(
            "#:schema x\n[[string]]\nsource = \"ようこそ\"\ntext = \"Welcome\"\ncontext = \"sign\"\n",
        )
        .unwrap();
        assert_eq!(c.get("en", "ようこそ"), Some("Welcome"));
        assert_eq!(c.get("en", "missing"), None);
        assert_eq!(c.get("ja", "ようこそ"), None);
    }

    #[test]
    fn a_duplicate_source_is_an_error_at_the_second_entry() {
        let d =
            catalog("[[string]]\nsource = \"a\"\ntext = \"b\"\n[[string]]\nsource = \"a\"\ntext = \"c\"\n")
                .unwrap_err();
        assert_eq!((d[0].line, d[0].column), (5, 10), "points at the second `source`");
        assert!(d[0].message.contains("twice"), "{}", d[0].message);
    }

    #[test]
    fn empty_values_unknown_keys_and_bad_stems_are_errors() {
        for text in [
            "[[string]]\nsource = \"\"\ntext = \"x\"\n",
            "[[string]]\nsource = \"x\"\ntext = \"\"\n",
            "[[string]]\nsource = \"x\"\ntext = \"y\"\nextra = 1\n",
        ] {
            assert!(catalog(text).is_err(), "{text}");
        }
        let mut files = PackageFiles::new();
        files.insert("text/EN.toml", b"".to_vec()).unwrap();
        let d = TextCatalog::load(&files).unwrap_err();
        assert!(d[0].message.contains("language code"), "{}", d[0].message);
    }
}
