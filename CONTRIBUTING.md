# Contributing

Thanks for helping. Before opening a pull request, run:

```powershell
cargo test
cargo fmt --check
cargo clippy --all-targets -- -D warnings
```

## Note: content comes from Microsoft

csdoc adds no hand-written prose. If a description or example is wrong, fix it upstream in [`dotnet/dotnet-api-docs`](https://github.com/dotnet/dotnet-api-docs); the site picks it up on the next rebuild. Changes here should be about how things are rendered.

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
| `src/linkcheck.rs`                                 | local link checker (report only)                                           |
| `static/`                                          | csdoc's small additions: search script, loader, CSS, logo                  |
| `.github/workflows/`                               | `pages.yml` builds and deploys; `upstream.yml` polls dotnet-api-docs       |
