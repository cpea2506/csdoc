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
mod web_assets;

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
    let env = |name: &str| std::env::var(name).ok().filter(|value| !value.is_empty());
    let framework = env("CSDOC_FRAMEWORK").unwrap_or_else(|| "net-10.0".into());
    let output_dir = PathBuf::from(env("CSDOC_OUT").unwrap_or_else(|| "target/doc".into()));
    let ns = env("CSDOC_NS");

    let repo = if let Some(dir) = env("CSDOC_REPO") {
        PathBuf::from(dir)
    } else {
        let repo = fetch::default_repo_dir();
        let started = Instant::now();
        fetch::fetch(&repo)?;
        println!(
            "Fetched {} in {:.1}s ({})",
            repo.display(),
            started.elapsed().as_secs_f64(),
            fetch::revision(&repo).unwrap_or_default()
        );

        repo
    };
    build(&repo, &framework, &output_dir, ns.as_deref())?;
    report_links(&output_dir);

    Ok(())
}

fn build(repo: &Path, framework: &str, output_dir: &Path, ns: Option<&str>) -> Result<()> {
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

    let started = Instant::now();
    let model = model::Model::build(&xml, &fw, ns);
    println!(
        "Indexed {} namespaces, {} types, {} members in {:.1}s ({} type files missing)",
        model.namespaces.len(),
        model.types.len(),
        model.member_count(),
        started.elapsed().as_secs_f64(),
        model.missing_files
    );

    let started = Instant::now();
    let version = format!(".NET {}", framework.trim_start_matches("net-"));
    let source_rev = fetch::revision(repo).unwrap_or_default();
    let assets = assets::Assets::load()?;
    println!(
        "Using rustdoc {} frontend from {}",
        assets.rustdoc_version,
        assets.dir.display()
    );
    let site = render::Site {
        model: &model,
        output_dir: output_dir.to_path_buf(),
        repo: repo.to_path_buf(),
        version,
        source_rev,
        assets,
        web: web_assets::WebAssets::new(),
    };
    let stats = site.build()?;

    if let Some(n) = outputs::write_dump()? {
        println!("Dumped {n} runnable example blocks for tools/example-runner");
    }

    // Only shown with one decimal, so the rounding of a huge byte count does not matter.
    #[allow(clippy::cast_precision_loss)]
    let megabytes = stats.bytes as f64 / 1_048_576.0;

    println!(
        "Wrote {} files + {} rustdoc assets ({megabytes:.1} MB) to {} in {:.1}s{}",
        stats.pages,
        stats.assets,
        output_dir.display(),
        started.elapsed().as_secs_f64(),
        if stats.failed > 0 {
            format!(", {} pages failed", stats.failed)
        } else {
            String::new()
        }
    );
    println!(
        "Total {:.1}s. Open {}",
        start.elapsed().as_secs_f64(),
        output_dir.join("System").join("index.html").display()
    );

    Ok(())
}

/// Print a local link check of the generated site (informational; never fails the build).
fn report_links(output_dir: &Path) {
    let started = Instant::now();
    let report = linkcheck::check(output_dir);
    println!(
        "Checked {} local links in {} files in {:.1}s: {} broken",
        report.links,
        report.files,
        started.elapsed().as_secs_f64(),
        report.broken.len()
    );

    for (file, href) in report.broken.iter().take(20) {
        println!(
            "  {} -> {href}",
            file.strip_prefix(output_dir).unwrap_or(file).display()
        );
    }
}
