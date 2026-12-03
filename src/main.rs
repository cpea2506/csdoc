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
mod render;
mod serve;
mod sig;

use anyhow::{Result, bail};
use clap::{Parser, Subcommand};
use std::path::PathBuf;
use std::time::Instant;

#[derive(Parser)]
#[command(
    name = "csdoc",
    version,
    about = "rustdoc-style docs for the .NET base class library"
)]
struct Cli {
    #[command(subcommand)]
    command: Cmd,
}

#[derive(Subcommand)]
enum Cmd {
    /// Download or update dotnet/dotnet-api-docs (xml/ and snippets/csharp/ only).
    Fetch {
        /// Where to keep the checkout [default: ~/.cache/csdoc/dotnet-api-docs]
        #[arg(long)]
        repo: Option<PathBuf>,
    },
    /// Generate the HTML site.
    Build {
        #[arg(long)]
        repo: Option<PathBuf>,
        /// Framework moniker from xml/FrameworksIndex (net-10.0, net-9.0, net-8.0, …)
        #[arg(long, default_value = "net-10.0")]
        framework: String,
        /// Output directory
        #[arg(long, default_value = "target/doc")]
        out: PathBuf,
        /// Only include namespaces matching this pattern (trailing * allowed), e.g. "System.Collections*"
        #[arg(long)]
        ns: Option<String>,
        /// Verify all local links after building
        #[arg(long)]
        check_links: bool,
        /// Open the result in a browser via a local server
        #[arg(long)]
        open: bool,
    },
    /// Serve the generated site on localhost.
    Serve {
        #[arg(long, default_value = "target/doc")]
        out: PathBuf,
        #[arg(long, default_value_t = 8080)]
        port: u16,
        /// Do not open a browser
        #[arg(long)]
        no_open: bool,
    },
    /// Check local links in an already generated site.
    CheckLinks {
        #[arg(long, default_value = "target/doc")]
        out: PathBuf,
    },
}

fn main() -> Result<()> {
    match Cli::parse().command {
        Cmd::Fetch { repo } => {
            let repo = repo.unwrap_or_else(fetch::default_repo_dir);
            let t = Instant::now();
            fetch::fetch(&repo)?;
            println!(
                "Fetched {} in {:.1}s ({})",
                repo.display(),
                t.elapsed().as_secs_f64(),
                fetch::revision(&repo).unwrap_or_default()
            );
        }
        Cmd::Build {
            repo,
            framework,
            out,
            ns,
            check_links,
            open,
        } => {
            let repo = repo.unwrap_or_else(fetch::default_repo_dir);
            build(&repo, &framework, &out, ns.as_deref(), check_links)?;
            if open {
                serve::serve(&out, 8080, true)?;
            }
        }
        Cmd::Serve { out, port, no_open } => serve::serve(&out, port, !no_open)?,
        Cmd::CheckLinks { out } => {
            if !report_links(&out) {
                std::process::exit(1);
            }
        }
    }
    Ok(())
}

fn build(
    repo: &std::path::Path,
    framework: &str,
    out: &std::path::Path,
    ns: Option<&str>,
    check_links: bool,
) -> Result<()> {
    let xml = repo.join("xml");
    if !xml.is_dir() {
        bail!("{} not found. Run `csdoc fetch` first.", xml.display());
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

    if check_links && !report_links(out) {
        bail!("broken links found");
    }
    Ok(())
}

fn report_links(out: &std::path::Path) -> bool {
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
    r.broken.is_empty()
}
