# Third-party notices

csdoc's source code is MIT licensed (see `LICENSE`). The sites it generates also
contain material from the sources below, under their own licenses. This file and
`LICENSE` are published with the generated site.

## .NET API documentation

- **Source:** <https://github.com/dotnet/dotnet-api-docs> (the XML behind learn.microsoft.com/dotnet/api)
- **Copyright:** © .NET Foundation and Contributors / Microsoft Corporation
- **Documentation text** (descriptions, remarks, parameters, return values): [Creative Commons Attribution 4.0 International (CC BY 4.0)](https://creativecommons.org/licenses/by/4.0/). Full text: <https://github.com/dotnet/dotnet-api-docs/blob/main/LICENSE>
- **Code samples** (the snippets under `snippets/csharp`): the MIT License, © Microsoft Corporation. Full text: <https://github.com/dotnet/dotnet-api-docs/blob/main/LICENSE-CODE>

**Changes made:** the XML is converted to HTML pages, signatures are re-rendered,
and items without an official example get a generated one, labeled as such on the
page. csdoc is not affiliated with or endorsed by Microsoft or the .NET Foundation.

## Browser code (Leptos, wasm-bindgen)

- **What:** csdoc's search, namespace sidebar and copy-path button are Rust code compiled to WebAssembly (`static.files/csdoc-web-*.wasm`). The compiled file contains code from [Leptos](https://github.com/leptos-rs/leptos), [wasm-bindgen](https://github.com/rustwasm/wasm-bindgen) (also `js-sys` and `web-sys`), and the crates they use, such as `reactive_graph`, `tachys`, `hashbrown` and `futures`.
- **License:** MIT or Apache-2.0 for these crates. Each crate's license text is in its source package on crates.io.

## rustdoc frontend

- **What:** rustdoc's stylesheets and scripts (`rustdoc-*.css`, `main-*.js`, `settings-*.js`, `storage-*.js`, ...), copied from the installed Rust toolchain's `rust-docs` component at build time and published in the site's `static.files/`.
- **Copyright:** The Rust Project Developers
- **License:** MIT OR Apache-2.0. The toolchain's license texts (`LICENSE-MIT-*.txt`, `LICENSE-APACHE-*.txt`, `COPYRIGHT-*.txt`) are copied into `static.files/` next to the files.

## Fonts

Copied from the same toolchain into `static.files/` and licensed under the
[SIL Open Font License 1.1](https://openfontlicense.org). Each font's license
text is published next to it (`*-LICENSE-*.txt`).

| Font                   | Copyright                                              |
| ---------------------- | ------------------------------------------------------ |
| Fira Sans, Fira Mono   | The Mozilla Foundation and Telefonica S.A.             |
| Source Serif 4         | Adobe                                                  |
| Source Code Pro        | Adobe Systems Incorporated                             |
| NanumBarunGothic       | NAVER Corporation                                      |
