# Third-party notices and distribution

PromptPad's original source is MIT licensed; see [LICENSE](LICENSE).

The binary statically links Rust crates resolved through `Cargo.lock`. For the macOS Apple Silicon build of version 0.3.0 that is 198 crates. Every one is available under a permissive licence: most offer MIT or Apache-2.0, and others use Zlib, ISC, BSD, Unlicense or Unicode-3.0 terms. The exceptions worth noting are:

| Component | Version | Use | Licence |
| --- | --- | --- | --- |
| eframe / egui | 0.38.1 | Window, input and drawing | MIT OR Apache-2.0 |
| SQLite (via rusqlite and libsqlite3-sys) | 3.55.0, compiled from source | Local drafts, templates, snippets and checkpoints | [Public domain](https://www.sqlite.org/copyright.html); the Rust bindings are MIT |
| epaint_default_fonts | 0.38.1 | Fallback glyphs embedded in the binary: Ubuntu Light, Hack, Noto Emoji and emoji-icon-font | MIT OR Apache-2.0 for the crate. Ubuntu Light: Ubuntu Font Licence 1.0. Noto Emoji: SIL Open Font Licence 1.1. Hack: MIT, with Bitstream Vera and public-domain DejaVu portions. emoji-icon-font: MIT. Texts in [licenses/fonts](licenses/fonts) |
| option-ext | 0.2.0 | Used unmodified by `dirs` | MPL-2.0 |
| self_cell | 1.3.0 | Used by pulldown-cmark | Apache-2.0 OR GPL-2.0-only; used under Apache-2.0 |

On macOS, PromptPad draws with the system's own San Francisco fonts, which are loaded from `/System/Library/Fonts` at run time and are not redistributed.

To regenerate the inventory, run `cargo metadata --format-version 1 --filter-platform aarch64-apple-darwin` and read each resolved package's `license` field, or use a tool such as `cargo about`. Builds for other platforms resolve slightly different crates. This summary is distribution information, not legal advice or a claim that a third-party legal review has been completed.

`scripts/package-macos.sh` copies this notice, the MIT licence and the font licence texts into the app bundle. There are no bundled frameworks, model files or network services.
