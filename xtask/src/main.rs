//! Build tasks for the repository.
//!
//! `cargo xtask web` compiles the browser code in `web/` to WebAssembly and writes the files
//! the site generator embeds into `web/dist/`:
//!
//! - `csdoc_web.js`: the JavaScript glue made by wasm-bindgen, plus a small start-up script
//!   that loads the WebAssembly file (see `BOOTSTRAP`);
//! - `csdoc_web_bg.wasm`: the compiled code;
//! - `csdoc_web_bytes.js`: the same WebAssembly as base64, for pages opened from disk
//!   (`file://`), where browsers refuse to fetch a `.wasm` file.
//!
//! wasm-bindgen is used as a library (`wasm-bindgen-cli-support`), so no separate command line
//! tool has to be installed or kept at a matching version. `wasm-opt` (from binaryen) makes the
//! file smaller and is used when it is on `PATH`.
//!
//! `cargo xtask web --keep-names` keeps the function names in the WebAssembly, to find out
//! which code makes the file big.

use anyhow::{Context, Result, bail};
use base64::Engine as _;
use std::path::{Path, PathBuf};
use std::process::Command;

const PACKAGE: &str = "csdoc-web";
const WASM_NAME: &str = "csdoc_web";

/// Runs after the glue code has been defined. It loads the WebAssembly next to this script,
/// and only once, however many times the script is included.
///
/// The names in quotes are replaced with the real (hashed) file names when the site is written.
const BOOTSTRAP: &str = r#"
(function () {
  "use strict";

  if (window.csdocWebStarted) {
    return;
  }

  window.csdocWebStarted = true;

  const script = document.currentScript;
  const base = script.src.slice(0, script.src.lastIndexOf("/") + 1);

  if (location.protocol !== "file:") {
    wasm_bindgen({ module_or_path: base + "csdoc_web_bg.wasm" });
    return;
  }

  // Browsers do not let a page opened from disk fetch a .wasm file, so it comes as base64
  // in a script instead.
  const bytes = document.createElement("script");
  bytes.src = base + "csdoc_web_bytes.js";
  bytes.onload = () => {
    const binary = atob(window.csdocWebBytes);
    const module_or_path = Uint8Array.from(binary, (ch) => ch.charCodeAt(0));
    wasm_bindgen({ module_or_path });
  };
  document.head.appendChild(bytes);
})();
"#;

fn main() -> Result<()> {
    let mut arguments = std::env::args().skip(1);

    if arguments.next().as_deref() == Some("web") {
        return build_web(arguments.any(|argument| argument == "--keep-names"));
    }

    eprintln!("usage: cargo xtask web [--keep-names]");
    std::process::exit(2);
}

fn workspace_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("xtask lives one level below the workspace root")
        .to_path_buf()
}

fn build_web(keep_names: bool) -> Result<()> {
    let root = workspace_root();
    let target_dir =
        std::env::var_os("CARGO_TARGET_DIR").map_or_else(|| root.join("target"), PathBuf::from);
    let dist = root.join("web/dist");

    compile(&root)?;

    let compiled = target_dir
        .join("wasm32-unknown-unknown/wasm-release")
        .join(format!("{WASM_NAME}.wasm"));

    std::fs::create_dir_all(&dist)?;
    generate_glue(&compiled, &dist, keep_names)?;

    let wasm_path = dist.join(format!("{WASM_NAME}_bg.wasm"));
    optimize(&wasm_path)?;

    let glue_path = dist.join(format!("{WASM_NAME}.js"));
    let glue = std::fs::read_to_string(&glue_path)?;
    std::fs::write(&glue_path, format!("{glue}\n{BOOTSTRAP}"))?;

    let wasm = std::fs::read(&wasm_path)?;
    let encoded = base64::engine::general_purpose::STANDARD.encode(&wasm);
    std::fs::write(
        dist.join(format!("{WASM_NAME}_bytes.js")),
        format!("window.csdocWebBytes = \"{encoded}\";\n"),
    )?;

    report(&dist)
}

/// `cargo build` for the browser, with the size-first profile from the root `Cargo.toml`.
fn compile(root: &Path) -> Result<()> {
    let cargo = std::env::var("CARGO").unwrap_or_else(|_| "cargo".into());
    let status = Command::new(cargo)
        .current_dir(root)
        .args(["build", "--package", PACKAGE])
        .args([
            "--target",
            "wasm32-unknown-unknown",
            "--profile",
            "wasm-release",
        ])
        .status()
        .context("running cargo")?;

    if !status.success() {
        bail!(
            "building {PACKAGE} failed. If the target is missing, run: \
             rustup target add wasm32-unknown-unknown"
        );
    }

    Ok(())
}

/// The JavaScript glue and the processed `.wasm`, written to `dist`.
fn generate_glue(compiled: &Path, dist: &Path, keep_names: bool) -> Result<()> {
    let mut bindgen = wasm_bindgen_cli_support::Bindgen::new();

    bindgen
        .input_path(compiled)
        .out_name(WASM_NAME)
        .typescript(false)
        .remove_name_section(!keep_names)
        .remove_producers_section(true);
    // A plain script (not an ES module), so it also works when a page is opened from disk.
    bindgen.no_modules(true)?;
    bindgen.generate(dist)?;

    Ok(())
}

/// Shrink the file with `wasm-opt` if it is installed; otherwise keep it as it is.
fn optimize(wasm_path: &Path) -> Result<()> {
    let wasm_opt = std::env::var("WASM_OPT").unwrap_or_else(|_| "wasm-opt".into());
    let optimized = wasm_path.with_extension("opt.wasm");
    let result = Command::new(&wasm_opt)
        // Smallest size; allow every feature the compiler may have used.
        .args(["-Oz", "--all-features"])
        .arg(wasm_path)
        .arg("-o")
        .arg(&optimized)
        .status();

    match result {
        Ok(status) if status.success() => {
            std::fs::rename(&optimized, wasm_path)?;
        }
        Ok(status) => bail!("{wasm_opt} failed ({status})"),
        Err(_) => eprintln!(
            "note: {wasm_opt} was not found, so the WebAssembly is not size-optimized. \
             Install binaryen to make it smaller."
        ),
    }

    Ok(())
}

/// Print each output file's size, raw and gzip-compressed (what a browser downloads).
fn report(dist: &Path) -> Result<()> {
    println!("web/dist:");

    for name in [
        format!("{WASM_NAME}.js"),
        format!("{WASM_NAME}_bg.wasm"),
        format!("{WASM_NAME}_bytes.js"),
    ] {
        let path = dist.join(&name);
        let raw = std::fs::metadata(&path)?.len();
        let gzip = Command::new("gzip")
            .args(["-9", "-c"])
            .arg(&path)
            .output()
            .map_or(0, |output| output.stdout.len());

        println!("  {name:<24} {raw:>9} bytes   {gzip:>9} bytes gzip");
    }

    Ok(())
}
