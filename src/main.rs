//! csdoc — rustdoc-style documentation for the .NET base class library.
//!
//! Data source: Microsoft's official API reference repository
//! <https://github.com/dotnet/dotnet-api-docs>, the same XML that
//! learn.microsoft.com/dotnet/api is built from.

mod aliases;
mod assets;
mod docs;
mod ecma;
mod examples;
mod fetch;
mod frameworks;
mod highlight;
mod kind;
mod linkcheck;
mod model;
mod outputs;
mod render;
mod sig;

use anyhow::{Result, bail};
use std::path::{Path, PathBuf};
use std::time::Instant;

/// Everything is configured through environment variables; there are no arguments.
///
/// | Variable          | Default                          | Meaning                                  |
/// | ----------------- | -------------------------------- | ---------------------------------------- |
/// | `CSDOC_REPO`      | fetched to `~/.cache/csdoc/...`  | use this dotnet-api-docs checkout as is  |
/// | `CSDOC_FRAMEWORK` | `net-10.0`                       | moniker from `xml/FrameworksIndex`       |
/// | `CSDOC_OUT`       | `target/doc`                     | output directory                         |
/// | `CSDOC_NS`        | all                              | only namespaces matching, e.g. `System*` |
fn main() -> Result<()> {
    let env = |name: &str| std::env::var(name).ok().filter(|v| !v.is_empty());
    let framework = env("CSDOC_FRAMEWORK").unwrap_or_else(|| "net-10.0".into());
    let out = PathBuf::from(env("CSDOC_OUT").unwrap_or_else(|| "target/doc".into()));
    let ns = env("CSDOC_NS");

    let repo = match env("CSDOC_REPO") {
        Some(dir) => PathBuf::from(dir),
        None => {
            let repo = fetch::default_repo_dir();
            let t = Instant::now();
            fetch::fetch(&repo)?;
            println!(
                "Fetched {} in {:.1}s ({})",
                repo.display(),
                t.elapsed().as_secs_f64(),
                fetch::revision(&repo).unwrap_or_default()
            );
            repo
        }
    };
    build(&repo, &framework, &out, ns.as_deref())?;
    report_links(&out);
    Ok(())
}

fn build(repo: &Path, framework: &str, out: &Path, ns: Option<&str>) -> Result<()> {
    let xml = repo.join("xml");
    if !xml.is_dir() {
        bail!(
            "{} not found; CSDOC_REPO must be a dotnet-api-docs checkout",
            xml.display()
        );
    }
    let start = Instant::now();
    let fw = frameworks::Framework::load(&xml, framework)?;
    println!(
        "Framework {framework}: {} namespaces, {} types in index",
        fw.namespaces.len(),
        fw.type_count()
    );

    let t = Instant::now();
    let model = model::Model::build(&xml, &fw, ns)?;
    println!(
        "Indexed {} namespaces, {} types, {} members in {:.1}s ({} type files missing)",
        model.namespaces.len(),
        model.types.len(),
        model.member_count(),
        t.elapsed().as_secs_f64(),
        model.missing_files
    );

    let t = Instant::now();
    let version = format!(".NET {}", framework.trim_start_matches("net-"));
    let source_rev = fetch::revision(repo)
        .map(|r| format!("(api-docs {r})"))
        .unwrap_or_default();
    let assets = assets::Assets::load()?;
    println!(
        "Using rustdoc {} frontend from {}",
        assets.rustdoc_version,
        assets.dir.display()
    );
    let site = render::Site {
        model: &model,
        out: out.to_path_buf(),
        repo: repo.to_path_buf(),
        version,
        source_rev,
        assets,
    };
    let stats = site.build()?;
    if let Some(n) = outputs::write_dump()? {
        println!("Dumped {n} runnable example blocks for tools/run-examples.ps1");
    }
    println!(
        "Wrote {} files + {} rustdoc assets ({:.1} MB) to {} in {:.1}s{}",
        stats.pages,
        stats.assets,
        stats.bytes as f64 / 1_048_576.0,
        out.display(),
        t.elapsed().as_secs_f64(),
        if stats.failed > 0 {
            format!(", {} pages failed", stats.failed)
        } else {
            String::new()
        }
    );
    println!(
        "Total {:.1}s. Open {}",
        start.elapsed().as_secs_f64(),
        out.join("System").join("index.html").display()
    );
    Ok(())
}

/// Print a local link check of the generated site (informational; never fails the build).
fn report_links(out: &Path) {
    let t = Instant::now();
    let r = linkcheck::check(out);
    println!(
        "Checked {} local links in {} files in {:.1}s: {} broken",
        r.links,
        r.files,
        t.elapsed().as_secs_f64(),
        r.broken.len()
    );
    for (file, href) in r.broken.iter().take(20) {
        println!(
            "  {} -> {href}",
            file.strip_prefix(out).unwrap_or(file).display()
        );
    }
}
