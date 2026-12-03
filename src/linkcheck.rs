//! Verifies that every local `href` in the generated site points to an existing file.

use rayon::prelude::*;
use std::path::{Path, PathBuf};

pub struct Report {
    pub files: usize,
    pub links: usize,
    pub broken: Vec<(PathBuf, String)>,
}

fn hrefs(html: &str) -> impl Iterator<Item = &str> {
    html.split("href=\"")
        .skip(1)
        .filter_map(|part| part.split('"').next())
}

fn is_local(href: &str) -> bool {
    !(href.is_empty()
        || href.starts_with('#')
        || href.starts_with("http://")
        || href.starts_with("https://")
        || href.starts_with("mailto:")
        || href.starts_with("javascript:")
        || href.starts_with("//"))
}

pub fn check(output_dir: &Path) -> Report {
    let files: Vec<PathBuf> = walkdir::WalkDir::new(output_dir)
        .into_iter()
        .filter_map(Result::ok)
        .filter(|entry| {
            entry
                .path()
                .extension()
                .is_some_and(|extension| extension == "html")
        })
        .map(walkdir::DirEntry::into_path)
        .collect();
    let results: Vec<(usize, Vec<(PathBuf, String)>)> = files
        .par_iter()
        .map(|file| {
            let Ok(html) = std::fs::read_to_string(file) else {
                return (0, Vec::new());
            };
            let dir = file.parent().unwrap_or(output_dir);
            let mut link_count = 0;
            let mut broken = Vec::new();

            for href in hrefs(&html).filter(|candidate| is_local(candidate)) {
                link_count += 1;
                let path = href.split(['#', '?']).next().unwrap_or(href);
                let path = path.replace("&amp;", "&").replace("%60", "`");

                if path.is_empty() {
                    continue;
                }

                if !dir.join(&path).exists() {
                    broken.push((file.clone(), href.to_string()));
                }
            }

            (link_count, broken)
        })
        .collect();
    Report {
        files: files.len(),
        links: results.iter().map(|result| result.0).sum(),
        broken: results.into_iter().flat_map(|result| result.1).collect(),
    }
}
