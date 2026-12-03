//! rustdoc's own frontend (CSS, fonts, `main.js`, `settings.js`, `storage.js`),
//! copied from the installed Rust toolchain (`rust-docs` component).
//!
//! The files carry content hashes in their names (`rustdoc-203241e4.css`), so we
//! discover them by prefix instead of hard-coding versions.

use anyhow::{Context, Result, bail};
use std::path::{Path, PathBuf};
use std::process::Command;

#[derive(Debug, Clone)]
pub struct Assets {
    pub dir: PathBuf,
    pub rustdoc_version: String,
    pub normalize_css: String,
    pub rustdoc_css: String,
    pub noscript_css: String,
    pub storage_js: String,
    pub main_js: String,
    pub settings_js: String,
}

/// `<sysroot>/share/doc/rust/html/static.files`, or `CSDOC_RUSTDOC_STATIC` when set.
pub fn locate() -> Result<PathBuf> {
    if let Some(dir) = std::env::var_os("CSDOC_RUSTDOC_STATIC") {
        return Ok(PathBuf::from(dir));
    }

    let output_dir = Command::new("rustc")
        .arg("--print")
        .arg("sysroot")
        .output()
        .context("running `rustc --print sysroot`")?;
    let sysroot = String::from_utf8_lossy(&output_dir.stdout)
        .trim()
        .to_string();
    let dir = Path::new(&sysroot)
        .join("share")
        .join("doc")
        .join("rust")
        .join("html")
        .join("static.files");

    if !dir.is_dir() {
        bail!(
            "rustdoc assets not found at {}.\nInstall them with `rustup component add rust-docs`, or set CSDOC_RUSTDOC_STATIC.",
            dir.display()
        );
    }

    Ok(dir)
}

/// Find `prefix-<hash>.<ext>` in the directory.
fn find(names: &[String], prefix: &str, ext: &str) -> Result<String> {
    names
        .iter()
        .find(|file_name| {
            file_name
                .strip_prefix(prefix)
                .and_then(|rest| rest.strip_suffix(ext))
                .is_some_and(|hash| {
                    !hash.is_empty() && hash.chars().all(|ch| ch.is_ascii_hexdigit())
                })
        })
        .cloned()
        .with_context(|| format!("rustdoc asset `{prefix}*{ext}` not found"))
}

impl Assets {
    pub fn load() -> Result<Assets> {
        let dir = locate()?;
        let names: Vec<String> = std::fs::read_dir(&dir)?
            .filter_map(std::result::Result::ok)
            .map(|entry| entry.file_name().to_string_lossy().into_owned())
            .collect();
        let rustdoc_version = Command::new("rustdoc")
            .arg("--version")
            .output()
            .ok()
            .map_or_default(|output| {
                String::from_utf8_lossy(&output.stdout)
                    .trim()
                    .trim_start_matches("rustdoc ")
                    .to_string()
            });
        Ok(Assets {
            normalize_css: find(&names, "normalize-", ".css")?,
            rustdoc_css: find(&names, "rustdoc-", ".css")?,
            noscript_css: find(&names, "noscript-", ".css")?,
            storage_js: find(&names, "storage-", ".js")?,
            main_js: find(&names, "main-", ".js")?,
            settings_js: find(&names, "settings-", ".js")?,
            rustdoc_version,
            dir,
        })
    }

    /// Copy every rustdoc static file (fonts included) into `<output_dir>/static.files`.
    /// rustdoc's own search files (`search-*.js`, `stringdex-*.js`) are skipped, because csdoc
    /// ships its own search script that reads its own index.
    pub fn copy_to(&self, output_dir: &Path) -> Result<usize> {
        let dest = output_dir.join("static.files");
        std::fs::create_dir_all(&dest)?;
        let mut copied = 0;

        for entry in std::fs::read_dir(&self.dir)? {
            let entry = entry?;
            let name = entry.file_name().to_string_lossy().into_owned();

            if name.starts_with("search-")
                || name.starts_with("stringdex-")
                || name.starts_with("scrape-examples-")
                || name.starts_with("src-script-")
            {
                continue;
            }

            std::fs::copy(entry.path(), dest.join(&name))
                .with_context(|| format!("copying {name}"))?;
            copied += 1;
        }

        Ok(copied)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_hashed_names() {
        let names: Vec<String> = [
            "rustdoc-203241e4.css",
            "favicon-32x32-eab170b8.png",
            "main-1814ead3.js",
        ]
        .iter()
        .map(std::string::ToString::to_string)
        .collect();
        assert_eq!(
            find(&names, "rustdoc-", ".css").unwrap(),
            "rustdoc-203241e4.css"
        );
        assert_eq!(find(&names, "main-", ".js").unwrap(), "main-1814ead3.js");
        assert!(find(&names, "settings-", ".js").is_err());
    }
}
