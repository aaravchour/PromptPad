# Contributing to PromptPad

Thanks for helping make long-form prompt writing more dependable. PromptPad is a local editor for prompts written **for** coding tools; it does not use AI itself. Keep changes focused on editing, preservation, performance and a calm native interface.

## Before starting

Read [AGENTS.md](AGENTS.md) and [architecture](docs/architecture.md). Discuss a large feature or a change to storage or file semantics in an issue before implementing it. Small bug fixes and documentation corrections can go directly to a pull request.

The application is written in Rust with eframe/egui, rusqlite (bundled SQLite) and pulldown-cmark. Do not add a web view, network service, AI client, telemetry or account system.

## Build and test

```sh
cargo build
cargo test
cargo clippy --all-targets -- -D warnings
```

`src/ui_tests.rs` drives the real UI headlessly with egui_kittest; set `PROMPTPAD_UI_SHOTS=<folder>` to also save rendered PNGs (needs a GPU). Custom widgets must report an accessible label (`Response::widget_info`) so screen readers and these tests can find them. IPC tests create temporary local Unix sockets and need permission to do so. Tests must use synthetic text and temporary profiles, never real user documents. On Linux, install the window-system headers listed in the [CI workflow](.github/workflows/build.yml), and report which native checks you actually ran.

## Code and tests

- `Doc::text` is the live source. Find, outline and storage use UTF-8 byte offsets, while egui's cursor counts chars; check both directions when changing search, selection or section code.
- Treat draft backup and explicit file save as distinct outcomes. Preserve atomic replacement, external-change checks, BOM and CRLF handling.
- Add commands to `app::commands()` so they appear in the `⋯` menu and the palette and get a checked, unique shortcut. Avoid permanent panels or controls that lack a working action.
- Add a focused regression test for bugs in editing, recovery, saving or command-line hand-off. Use [the manual checklist](docs/manual-checklist.md) for native input and accessibility cases that automated tests cannot establish.
- Record performance measurements with the hardware, build and method in [performance notes](docs/performance.md).

For a pull request, explain the user-visible change, how it was tested and any remaining risk. Screenshots should use synthetic prompts and temporary profiles. Do not commit credentials, user drafts, build output or screenshots containing personal data.

## Licences

New original contributions are submitted under the project's [MIT licence](LICENSE). A new dependency needs a licence compatible with redistribution and an entry in [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md) if it changes the summary there.
