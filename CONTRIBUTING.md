# Contributing

Thanks for helping. Before opening a pull request, run:

```sh
cargo xtask web
cargo test --workspace
cargo fmt --check
cargo clippy --workspace --all-targets -- -D warnings
```

`cargo xtask web` builds the browser code that the site generator embeds, so it has to run first (and again after any change under `web/`). It needs the WebAssembly target: `rustup target add wasm32-unknown-unknown`.

`tests.yml` runs the same commands on every push to `main` and on every pull request. It also checks the C# example runner (`dotnet build -warnaserror` and `dotnet format --verify-no-changes`, both in `tools/example-runner`).

## Note: content comes from Microsoft

csdoc adds no hand-written prose. If a description or example is wrong, fix it upstream in [`dotnet/dotnet-api-docs`](https://github.com/dotnet/dotnet-api-docs); the site picks it up on the next rebuild. Changes here should be about how things are rendered.

## Example output comments

Generated examples are whole programs in the style of Microsoft's snippets (using directives, a namespace, a named class and `Main`), each followed by what it printed (`// The example displays the following output:`). Their sample data is fixed, so every run prints the same thing. csdoc never runs code at build time; the output comes from `data/example-outputs.jsonl` (not in git; see below), keyed by a hash of each block's exact code. An example whose code changed has a new hash and no recorded output, so it is left out of the site until the file is refreshed: csdoc never shows an example that was not run. To refresh it (needs the .NET SDK, about an hour):

```sh
CSDOC_DUMP_EXAMPLES=target/blocks.jsonl cargo run --release
dotnet run --project tools/example-runner -c Release -- all target/blocks.jsonl   # add --limit 500 for a quick trial
```

(PowerShell: `$env:CSDOC_DUMP_EXAMPLES = "target/blocks.jsonl"; cargo run --release`.) The runner works the same on macOS, Linux and Windows; `--resume` continues an interrupted run in the same `--work` folder.

The Pages workflow does this on every deploy, so the live site is always current. Results are cached by block hash between runs, so after the first slow build (about 30 to 60 minutes) only new or changed blocks run. The result file is published with the site as `example-outputs.jsonl`, and the next deploy downloads it first, so it is never committed. If that step fails, the site builds with the last published copy. To see recorded output in a local build, download the file into `data/`: `curl -fsSL <site url>/example-outputs.jsonl -o data/example-outputs.jsonl`.

The runner compiles each block, runs it twice on this machine (second pass in reverse order), and keeps only outputs that match, are non-empty and short, and contain no local names. Blocks that use processes, the network, the registry, native memory or machine-specific values are skipped.

## Layout

| Path                                               | Role                                                                       |
| -------------------------------------------------- | -------------------------------------------------------------------------- |
| `src/main.rs`                                      | entry point: fetch (unless `CSDOC_REPO`), build, report links              |
| `src/fetch.rs`                                     | git sparse clone/update (curl + tar fallback)                              |
| `src/frameworks.rs`                                | `FrameworksIndex/<moniker>.xml` → namespaces, types, members               |
| `src/ecma.rs`, `src/kind.rs`                       | ECMA type XML → signatures, docs, members; type and member kinds           |
| `src/model.rs`                                     | pass 1: namespace tree, anchors, DocId/xref → URL table                    |
| `src/docs.rs`                                      | doc XML + DocFX markdown → HTML                                            |
| `src/sig.rs`, `src/highlight.rs`, `src/aliases.rs` | linked, highlighted C# declarations; the `int` → `System.Int32` alias table |
| `src/assets.rs`                                    | copies rustdoc's `static.files` from the toolchain (`CSDOC_RUSTDOC_STATIC`) |
| `src/render.rs`                                    | pass 2: every page in rustdoc's DOM, search index                          |
| `src/examples.rs`                                  | generated examples for items without an official one                       |
| `src/outputs.rs`, `data/`, `tools/`                | recorded example output: lookup, cache file, the runner that fills it      |
| `src/linkcheck.rs`                                 | local link checker (report only)                                           |
| `web/`                                             | browser code in Rust ([Leptos](https://leptos.dev)), compiled to WebAssembly: search (`search.rs`, `search_ui.rs`), sidebar and copy path (`page.rs`) |
| `xtask/`                                           | `cargo xtask web`: builds `web/` and writes `web/dist/` (not committed)    |
| `src/web_assets.rs`, `build.rs`                    | embed `web/dist/` in the program, with hashed file names; fail early if it is missing |
| `static/`                                          | csdoc's CSS, logo, and a placeholder script that rustdoc's search settings point to |
| `.github/workflows/`                               | `tests.yml` runs the checks; `pages.yml` builds and deploys; `upstream.yml` polls dotnet-api-docs |

## Browser code

The search, the namespace sidebar and the "copy path" button run in the browser as WebAssembly, written in Rust with Leptos.

- Size matters, because the code is downloaded on every first visit. `[profile.wasm-release]` in `Cargo.toml` is tuned for small size and is separate from `release`, which stays tuned for generating the site quickly. The index and the sidebar lists are read with a small purpose-built JSON reader (`web/src/json.rs`) instead of a general library, which saved about a third of the file.
- `cargo xtask web --keep-names` keeps function names in the output, so you can see which code makes the file big (analyze the build before `wasm-opt`, because it merges identical functions and the names stop matching).
- `wasm-opt` is limited to the WebAssembly features the Rust compiler uses (`FEATURES` in `xtask/src/main.rs`). With every feature on, binaryen wrote an encoding that browsers cannot load, so the result is also validated against the standard feature set.
- The search ranking is plain Rust with no browser code (`web/src/search.rs`), tested by `cargo test -p csdoc-web`.
- Pages opened from disk (`file://`) cannot fetch a `.wasm` file, so the start-up script loads the same code from a base64 copy (`csdoc-web-*-bytes.js`) in that case only. Over `http(s)` that file is never downloaded.

