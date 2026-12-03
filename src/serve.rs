//! Tiny static file server for previewing the generated site.

use anyhow::{Result, anyhow};
use std::path::{Component, Path, PathBuf};

fn content_type(path: &Path) -> &'static str {
    match path.extension().and_then(|e| e.to_str()).unwrap_or("") {
        "html" => "text/html; charset=utf-8",
        "css" => "text/css; charset=utf-8",
        "js" => "text/javascript; charset=utf-8",
        "svg" => "image/svg+xml",
        "json" => "application/json",
        "png" => "image/png",
        "woff2" => "font/woff2",
        _ => "application/octet-stream",
    }
}

/// Map a URL path to a file under `root`, refusing anything that escapes it.
fn resolve(root: &Path, url: &str) -> Option<PathBuf> {
    let path = url.split(['?', '#']).next().unwrap_or("/");
    let decoded = percent_decode(path);
    let mut out = root.to_path_buf();
    for comp in Path::new(decoded.trim_start_matches('/')).components() {
        match comp {
            Component::Normal(c) => out.push(c),
            Component::CurDir => {}
            _ => return None,
        }
    }
    if out.is_dir() {
        out.push("index.html");
    }
    Some(out)
}

fn percent_decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%'
            && i + 2 < b.len()
            && let Some(v) = std::str::from_utf8(&b[i + 1..i + 3])
                .ok()
                .and_then(|h| u8::from_str_radix(h, 16).ok())
        {
            out.push(v);
            i += 3;
            continue;
        }
        out.push(b[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

pub fn open_browser(url: &str) {
    let result = if cfg!(windows) {
        std::process::Command::new("cmd")
            .args(["/C", "start", "", url])
            .spawn()
    } else if cfg!(target_os = "macos") {
        std::process::Command::new("open").arg(url).spawn()
    } else {
        std::process::Command::new("xdg-open").arg(url).spawn()
    };
    if let Err(e) = result {
        eprintln!("could not open a browser: {e}");
    }
}

pub fn serve(root: &Path, port: u16, open: bool) -> Result<()> {
    if !root.join("System").join("index.html").exists() {
        return Err(anyhow!(
            "{} has no generated docs; run `csdoc build` first",
            root.display()
        ));
    }
    let server = tiny_http::Server::http(("127.0.0.1", port))
        .map_err(|e| anyhow!("binding port {port}: {e}"))?;
    let url = format!("http://localhost:{port}/System/index.html");
    println!("Serving {} at {url}  (Ctrl+C to stop)", root.display());
    if open {
        open_browser(&url);
    }
    for req in server.incoming_requests() {
        let file = resolve(root, req.url());
        let response = match file.as_deref().map(std::fs::read) {
            Some(Ok(bytes)) => {
                let ct = content_type(file.as_deref().unwrap());
                let header = tiny_http::Header::from_bytes("Content-Type", ct).unwrap();
                req.respond(tiny_http::Response::from_data(bytes).with_header(header))
            }
            _ => {
                req.respond(tiny_http::Response::from_string("404 Not Found").with_status_code(404))
            }
        };
        if let Err(e) = response {
            eprintln!("response error: {e}");
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn refuses_traversal() {
        let root = Path::new("site");
        assert!(resolve(root, "/../secret").is_none());
        assert_eq!(
            resolve(root, "/System/class.List%601.html").unwrap(),
            Path::new("site/System/class.List`1.html")
        );
    }
}
