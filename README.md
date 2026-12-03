# csdoc

C# documentation in the style of the Rust standard library.

<img width="1662" height="1341" alt="image" src="https://github.com/user-attachments/assets/9bbeb0b5-1eb3-4a88-803a-a6d3a0a25ba7" />

csdoc reads Microsoft's [`dotnet/dotnet-api-docs`](https://github.com/dotnet/dotnet-api-docs) (the XML behind learn.microsoft.com/dotnet/api) and builds a static site that looks and works like [doc.rust-lang.org/std](https://doc.rust-lang.org/std/index.html).

- **rustdoc's real frontend:** themes, settings, keyboard shortcuts and sidebar, copied from your Rust toolchain at build time.
- **Microsoft's own content:** descriptions, remarks, parameters and examples come from the XML. csdoc adds no hand-written prose.
- **An example for every item:** Microsoft's snippets when they exist, otherwise one generated from the signature, with an edge case where the docs list exceptions. Generated blocks are labeled.
- **One framework at a time:** only APIs that ship in it (default `net-10.0`).

## Usage

Requires Rust and the `rust-docs` component (`rustup component add rust-docs`).

```powershell
cargo run --release    # fetches dotnet-api-docs (~750 MB the first time) and writes target/doc
```

Preview with any static server, e.g. `python -m http.server -d target/doc`, then open `/System/index.html`.

There are no arguments. Optional environment variables:

| Variable          | Default                        | Meaning                                              |
| ----------------- | ------------------------------ | ---------------------------------------------------- |
| `CSDOC_REPO`      | fetched into `~/.cache/csdoc/` | use this dotnet-api-docs checkout, skip the fetch    |
| `CSDOC_FRAMEWORK` | `net-10.0`                     | any moniker in `xml/FrameworksIndex`                 |
| `CSDOC_OUT`       | `target/doc`                   | output folder                                        |
| `CSDOC_NS`        | all                            | only some namespaces, e.g. `System.Collections*`     |

## Publishing

GitHub Actions deploys the site to GitHub Pages on every push to `main`, and rebuilds it when `dotnet/dotnet-api-docs` changes (checked every 6 hours). One-time setup: **Settings → Pages → Source: GitHub Actions**.

## License

csdoc's code is MIT. Generated sites include Microsoft's .NET API docs (CC BY 4.0, samples MIT), rustdoc's frontend (MIT OR Apache-2.0) and its fonts (SIL OFL 1.1). See [`THIRD-PARTY-NOTICES.md`](THIRD-PARTY-NOTICES.md).
