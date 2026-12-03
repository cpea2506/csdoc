//! Downloads Microsoft's API reference source (`dotnet/dotnet-api-docs`).
//!
//! Uses a shallow, blob-filtered, sparse git clone of only `xml/` and
//! `snippets/csharp/`. Without git, falls back to curl + tar on the zip archive.

use anyhow::{Context, Result, bail};
use std::path::{Path, PathBuf};
use std::process::Command;

pub const REPO_URL: &str = "https://github.com/dotnet/dotnet-api-docs";
const ZIP_URL: &str = "https://codeload.github.com/dotnet/dotnet-api-docs/zip/refs/heads/main";
const SPARSE_PATHS: [&str; 2] = ["xml", "snippets/csharp"];

/// `~/.cache/csdoc`: where the API docs checkout lives.
pub fn cache_dir() -> PathBuf {
    let home = std::env::var_os("USERPROFILE")
        .or_else(|| std::env::var_os("HOME"))
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."));
    home.join(".cache").join("csdoc")
}

pub fn default_repo_dir() -> PathBuf {
    cache_dir().join("dotnet-api-docs")
}

fn run(cmd: &mut Command) -> Result<()> {
    let shown = format!("{cmd:?}");
    eprintln!("  $ {shown}");
    let status = cmd.status().with_context(|| format!("running {shown}"))?;
    if !status.success() {
        bail!("command failed ({status}): {shown}");
    }
    Ok(())
}

fn has_git() -> bool {
    Command::new("git")
        .arg("--version")
        .output()
        .map(|o| o.status.success())
        .unwrap_or(false)
}

pub fn fetch(repo: &Path) -> Result<()> {
    if repo.join(".git").exists() {
        eprintln!("Updating {}", repo.display());
        run(Command::new("git")
            .arg("-C")
            .arg(repo)
            .args(["sparse-checkout", "set"])
            .args(SPARSE_PATHS))?;
        run(Command::new("git")
            .arg("-C")
            .arg(repo)
            .args(["fetch", "--depth", "1", "origin", "main"]))?;
        // The cache is owned by csdoc, so it is safe to move it to the fetched commit.
        run(Command::new("git")
            .arg("-C")
            .arg(repo)
            .args(["reset", "--hard", "FETCH_HEAD"]))?;
        return Ok(());
    }
    if let Some(parent) = repo.parent() {
        std::fs::create_dir_all(parent)?;
    }
    if has_git() {
        eprintln!(
            "Cloning {REPO_URL} (sparse: xml/, snippets/csharp/) into {}",
            repo.display()
        );
        run(Command::new("git")
            .args([
                "clone",
                "--depth",
                "1",
                "--filter=blob:none",
                "--sparse",
                REPO_URL,
            ])
            .arg(repo))?;
        run(Command::new("git")
            .arg("-C")
            .arg(repo)
            .args(["sparse-checkout", "set"])
            .args(SPARSE_PATHS))?;
        return Ok(());
    }
    eprintln!("git not found; downloading the zip archive with curl instead (large download)");
    let parent = repo.parent().context("repo dir has no parent")?;
    let zip = parent.join("dotnet-api-docs-main.zip");
    run(Command::new("curl")
        .args(["-L", "--fail", "-o"])
        .arg(&zip)
        .arg(ZIP_URL))?;
    run(Command::new("tar")
        .arg("-xf")
        .arg(&zip)
        .arg("-C")
        .arg(parent)
        .args(
            SPARSE_PATHS
                .iter()
                .map(|p| format!("dotnet-api-docs-main/{p}")),
        ))?;
    std::fs::rename(parent.join("dotnet-api-docs-main"), repo)
        .context("renaming extracted folder")?;
    std::fs::remove_file(&zip).ok();
    Ok(())
}

/// `1a2b3c4 2026-12-01` for the checked-out commit, if this is a git checkout.
pub fn revision(repo: &Path) -> Option<String> {
    let out = Command::new("git")
        .arg("-C")
        .arg(repo)
        .args(["log", "-1", "--format=%h %cs"])
        .output()
        .ok()?;
    out.status
        .success()
        .then(|| String::from_utf8_lossy(&out.stdout).trim().to_string())
        .filter(|s| !s.is_empty())
}
