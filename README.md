# csdoc

C# API documentation in the style of the Rust standard library.

<img width="1662" height="1341" alt="csdoc showing a System namespace page" src="https://github.com/user-attachments/assets/9bbeb0b5-1eb3-4a88-803a-a6d3a0a25ba7" />

csdoc reads Microsoft's [`dotnet/dotnet-api-docs`](https://github.com/dotnet/dotnet-api-docs) (the XML behind learn.microsoft.com/dotnet/api) and generates a static site that looks and works like [doc.rust-lang.org/std](https://doc.rust-lang.org/std/index.html).

## Features

- **rustdoc's frontend**: themes, settings and keyboard shortcuts, copied from your Rust toolchain at build time. csdoc's own search and namespace sidebar are written in Rust ([Leptos](https://leptos.dev)) and run in the browser as WebAssembly.
- **Microsoft's content**: descriptions, remarks, parameters and examples come from the XML. csdoc adds no hand-written prose.
- **An example for every item**: Microsoft's snippets when they exist, otherwise one generated from the signature (labeled as generated), with an edge case where the docs list exceptions.
- **One framework at a time**: only APIs that ship in the chosen framework (default `net-10.0`).

## Quick start

**Requirements:** Rust, the `rust-docs` component (`rustup component add rust-docs`) and the WebAssembly target (`rustup target add wasm32-unknown-unknown`).

1. Build the browser code (search, sidebar, copy path), then the site:

   ```sh
   cargo xtask web
   cargo run --release
   ```

   `cargo xtask web` compiles the Rust code in `web/` to WebAssembly and shrinks it with [binaryen](https://github.com/WebAssembly/binaryen)'s `wasm-opt`, which is built from source as a normal dependency (the first run takes a few minutes; nothing has to be installed). It only needs to run again when the code in `web/` changes.

   This fetches `dotnet-api-docs` into `~/.cache/csdoc/` (first run only) and writes the site to `target/doc`.

2. Serve it with any static server:

   ```sh
   python3 -m http.server -d target/doc
   ```

3. Open <http://localhost:8000/System/index.html>.

## Configuration

csdoc takes no arguments. Set these environment variables to change its behavior:

| Variable          | Default                        | Description                                       |
| ----------------- | ------------------------------ | ------------------------------------------------- |
| `CSDOC_REPO`      | fetched into `~/.cache/csdoc/` | Path to an existing `dotnet-api-docs` checkout; skips the fetch |
| `CSDOC_FRAMEWORK` | `net-10.0`                     | Any moniker in `xml/FrameworksIndex`              |
| `CSDOC_OUT`       | `target/doc`                   | Output folder                                     |
| `CSDOC_NS`        | all                            | Limit to some namespaces, e.g. `System.Collections*` |

For a fast iteration loop, build a single namespace:

```sh
CSDOC_NS="System.Collections*" cargo run --release
```

On Windows PowerShell: `$env:CSDOC_NS = "System.Collections*"; cargo run --release`.

## Deploying your own copy

The included GitHub Actions workflows build the site and deploy it to GitHub Pages on every push to `main`, and rebuild it when `dotnet-api-docs` changes (checked every 6 hours). To use them in a fork, set **Settings → Pages → Source** to **GitHub Actions**.

## Contributing

Changes here should be about how things are rendered. Content errors belong upstream in `dotnet-api-docs`. See [CONTRIBUTING.md](CONTRIBUTING.md) for the checks to run and a map of the source code.

## License

csdoc's code is MIT. Generated sites include Microsoft's .NET API docs (CC BY 4.0, samples MIT), rustdoc's frontend (MIT OR Apache-2.0), its fonts (SIL OFL 1.1) and csdoc's own WebAssembly, which contains Leptos and wasm-bindgen (MIT OR Apache-2.0). See [THIRD-PARTY-NOTICES.md](THIRD-PARTY-NOTICES.md).
