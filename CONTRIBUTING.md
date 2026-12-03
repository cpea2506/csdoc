# Contributing

Thanks for helping. Before opening a pull request, run:

```sh
cargo test
cargo fmt --check
cargo clippy --all-targets -- -D warnings
```

## Note: content comes from Microsoft

csdoc adds no hand-written prose. If a description or example is wrong, fix it upstream in [`dotnet/dotnet-api-docs`](https://github.com/dotnet/dotnet-api-docs); the site picks it up on the next rebuild. Changes here should be about how things are rendered.

## Example output comments

Generated examples show what they print, like Microsoft's snippets (`// The example displays the following output:`). csdoc never runs code at build time; the output comes from `data/example-outputs.jsonl`, keyed by a hash of each block's exact code. A block whose code changed has a new hash and shows no output until the file is refreshed. To refresh it (needs the .NET SDK, about an hour):

```sh
CSDOC_DUMP_EXAMPLES=target/blocks.jsonl cargo run --release
dotnet run --project tools/example-runner -c Release -- all target/blocks.jsonl   # add --limit 500 for a quick trial
```

(PowerShell: `$env:CSDOC_DUMP_EXAMPLES = "target/blocks.jsonl"; cargo run --release`.) The runner works the same on macOS, Linux and Windows; `--resume` continues an interrupted run in the same `--work` folder.

The Pages workflow does this on every deploy, so the live site is always current. Results are cached by block hash between runs, so after the first slow build (about 30 to 60 minutes) only new or changed blocks run. If that step fails, the site builds with the committed `data/example-outputs.jsonl`; refresh it locally and commit it when you want the repository copy to match.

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
| `static/`                                          | csdoc's small additions: search script, loader, CSS, logo                  |
| `.github/workflows/`                               | `pages.yml` builds and deploys; `upstream.yml` polls dotnet-api-docs       |
