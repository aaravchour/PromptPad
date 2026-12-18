# PromptPad

**A native, offline editor for writing long prompts to any coding agent: Claude Code, Codex, Gemini CLI, OpenCode and anything that opens `$VISUAL`.**

[Website](https://aaravchour.github.io/PromptPad/) · [Setup for each agent](https://aaravchour.github.io/PromptPad/setup.html) · [Download](https://github.com/aaravchour/PromptPad/releases/latest)

[![Latest release](https://img.shields.io/github/v/release/aaravchour/PromptPad?include_prereleases)](https://github.com/aaravchour/PromptPad/releases)
[![Build and test](https://github.com/aaravchour/PromptPad/actions/workflows/build.yml/badge.svg)](https://github.com/aaravchour/PromptPad/actions/workflows/build.yml)
[![MIT licence](https://img.shields.io/badge/licence-MIT-blue)](LICENSE)
![macOS 11+, Apple Silicon and Intel](https://img.shields.io/badge/macOS-11%2B%20universal-lightgrey)

Writing a 40-line prompt in a one-line terminal input is painful. PromptPad is the editor that opens when your agent asks for one: write comfortably in Markdown, press **Save and return**, and the text goes straight back to the agent.

It never calls AI, makes no network requests, has no telemetry and needs no account. Your prompts stay plain UTF-8 files on your machine.

![PromptPad demo: writing a prompt, previewing it side by side, and pressing Save and return](site/demo.gif)

## Quick start

1. Install with Homebrew: `brew install --cask aaravchour/tap/promptpad`. Or download `PromptPad-…-macos-universal.dmg` from the [latest release](https://github.com/aaravchour/PromptPad/releases/latest) (Apple Silicon and Intel, macOS 11 or later), open it and drag **PromptPad** to **Applications**. The app is not notarised yet, so the first launch is blocked: open **System Settings › Privacy & Security**, scroll down and choose **Open Anyway** next to the PromptPad message, then confirm. You only do this once. You can also build it yourself (see **Build from source** below).
2. Make PromptPad your external editor (add this to `~/.zshrc`):

   ```sh
   export VISUAL="/Applications/PromptPad.app/Contents/MacOS/promptpad --wait"
   ```

   With Homebrew, `export VISUAL="promptpad --wait"` is enough.

3. In your agent, use its "edit prompt in external editor" key (`Ctrl+G` in Claude Code, Codex and Gemini CLI; `Ctrl+X` then `E` in OpenCode). Write the prompt, then press **Save and return** in the banner above the editor (`Shift+Cmd+Return`).

Any tool that opens `$VISUAL` or `$EDITOR` and waits for it works the same way, including `git commit`. You can also skip the setup entirely: write in PromptPad and use **Copy entire prompt** (`Cmd+Return`).

## Why PromptPad

- **Write immediately.** One calm editor window opens to a blank draft. No dashboard or setup flow; hint text says what to do.
- **Hand text back to your agent.** `--wait` blocks the caller until you choose Save and return. A banner keeps that button in view, and closing the draft cancels.
- **Reuse what works.** A library beside the editor holds drafts, folders, templates and snippets, with search and filters.
- **Navigate long prompts.** Heading outline, section actions, find and replace with a live match count, and side-by-side Markdown preview.
- **Edit your agents' own files.** Agent files… (`Shift+Cmd+A`) lists the instruction Markdown of coding agents installed on this computer, such as Claude Code, Codex, Gemini CLI, Cursor and Hermes Agent.
- **Keep the source intact.** Plain UTF-8 files, an existing BOM and CRLF line endings preserved, atomic saves with external-change checks.
- **Native and small.** A single Rust binary of about 10 MB, drawn with egui through OpenGL. No web view and no bundled frameworks.

| Library beside the editor | Dark appearance |
| --- | --- |
| ![A library of folders, prompts and templates](docs/screenshots/rust/light-library.png) | ![The editor in dark appearance](docs/screenshots/rust/dark-editor.png) |

Screenshots use synthetic prompts and temporary profiles.

## Privacy

PromptPad makes no network requests and has no telemetry or account. Drafts, templates, snippets and checkpoints live in local SQLite under `~/Library/Application Support/PromptPad/PromptPad/` on macOS. Local storage is not encrypted and is not an off-device backup. Preview renders Markdown locally, never loads images or other external resources, and runs no scripts.

## FAQ

**Does PromptPad use AI?** No. It is an editor for text you send to AI tools. It never connects to them; it only hands text back through `--wait` or the clipboard.

**Why not just use VS Code or Vim?** You can. PromptPad is for people who want something that opens quickly, stays out of the way, and keeps reusable prompts and templates in one place.

**Which agents does it work with?** Any tool that launches `$VISUAL` or `$EDITOR` and waits for it to exit. For anything else, Copy entire prompt works everywhere.

**Windows or Linux?** Each release has preview builds: a zip with `PromptPad.exe` for 64-bit Windows, and a tarball for 64-bit Linux, which needs GTK 3 installed. CI builds and tests them, but only macOS has been run by hand. On Windows a second launch opens a second window instead of reusing the running one.

## Use the editor

| Task | Where |
| --- | --- |
| New, Open, Save, Save As | `⋯` menu, or `Cmd+N`, `Cmd+O`, `Cmd+S`, `Shift+Cmd+S` |
| Return text to a waiting tool | **Save and return** in the banner, or `Shift+Cmd+Return` |
| Copy every source character | `Cmd+Return` |
| Search or replace | `Cmd+F`, `Alt+Cmd+F`; `Cmd+G` and `Shift+Cmd+G` step through matches |
| Format a selection | Right-click the text, or `Cmd+B`, `Cmd+I`, `Cmd+U`, `Cmd+E` |
| Navigate or rearrange headings | `Shift+Cmd+O` opens the outline; `Alt+Cmd+↑/↓` moves a section |
| Show or hide the library | The sidebar button beside the window controls, or `Cmd+.` |
| Write, Preview, Split | The switcher at the top right, or `Alt+Cmd+1/2/3`; Escape leaves Preview |
| Every other command | Command palette, `Shift+Cmd+P`; switch prompts with `Cmd+K` |
| Edit installed agents' instruction files | `Shift+Cmd+A` |

The `⋯` menu lists every command with its shortcut. On Windows and Linux, `Ctrl` replaces `Cmd`. Preview does not render diagrams, mathematics or images.

<details>
<summary><strong>Command-line and external-editor hand-off</strong></summary>

```sh
/Applications/PromptPad.app/Contents/MacOS/promptpad /path/to/prompt.md
/Applications/PromptPad.app/Contents/MacOS/promptpad --new
/Applications/PromptPad.app/Contents/MacOS/promptpad --wait /path/to/prompt.md
```

`--wait` can begin with a missing file. **Save and return** writes it and exits the caller with status 0. Closing the draft or the app cancels the caller with status 2. Separate callers can wait on separate files; a second waiter for the same open document is rejected. On macOS and Linux the running instance is reused through a per-user Unix socket that only you can open, with no TCP server.

</details>

<details>
<summary><strong>Agent files</strong></summary>

Agent files… (`Shift+Cmd+A`) lists the instruction Markdown of coding agents found on this computer, such as Claude Code (`~/.claude`), Codex (`~/.codex`), Hermes Agent (`~/.hermes`), Gemini CLI, Cursor, OpenCode, Amp, Windsurf, Qwen Code, Kiro and Cline. Open a global rules file, persona, memory, sub-agent, command or skill and edit it like any prompt. Well-known files that do not exist yet are listed so you can create them on save. Add any other folder from the same dialog. Detection only lists files; nothing changes until you save.

</details>

<details>
<summary><strong>Build from source</strong></summary>

Install Rust 1.85 or newer with [rustup](https://rustup.rs). On macOS, `brew install rustup && rustup default stable` also works. Then:

```sh
cargo run --release
cargo test
```

To make the macOS app, run `scripts/package-macos.sh`. It builds for Apple Silicon and Intel, combines them into one universal `dist/PromptPad.app`, signs it ad hoc and wraps it in `dist/PromptPad-<version>-macos-universal.dmg`. With Xcode 26 or later installed, the app gets its Liquid Glass icon; otherwise it uses a static version. It is not notarised or Developer ID signed.

On Linux, install the GTK 3, xkbcommon, Wayland and XCB development headers first; the [CI workflow](.github/workflows/build.yml) lists the Ubuntu package names. A CI build does not establish a native manual pass or a distributable binary.

</details>

<details>
<summary><strong>Files and recovery</strong></summary>

PromptPad edits UTF-8 plain text and Markdown, with or without a UTF-8 BOM. It rejects binary, NUL-containing and invalid UTF-8 input. New drafts use LF line endings. A file that uses CRLF throughout is saved back with CRLF; any other file is saved with its bytes as edited. Saving to a symbolic-link destination or a read-only file is refused. If another program changes an open file, a banner offers to reload it or keep your version, and saving asks before overwriting.

Draft backups and explicit file saves are separate operations. Recovery storage is **not** the same as saving the original file, and the status bar says which one happened. File saves use atomic replacement. `PROMPTPAD_PROFILE_DIR` overrides the profile directory for isolated use and tests.

See [recovery and file behaviour](docs/recovery.md) for failure cases and [architecture](docs/architecture.md) for module ownership.

</details>

<details>
<summary><strong>Performance, verification and known limits</strong></summary>

`cargo test` runs 28 tests. They cover file preservation and conflict detection, UTF-8 index conversion, find and replace, outline parsing and section moves, storage migrations and recovery, agent-file detection, and a full `--wait` round trip over the local socket.

One Release sample on an Apple M5 Mac measured about **130 MB** physical footprint for a blank editor. Most of it is GPU memory: window back buffers and OpenGL driver allocations. That is several times the earlier Qt build's 24 MB; see [performance notes](docs/performance.md).

Compared with the earlier Qt build, this version has no code folding, multiple carets or line numbers. It has no Finder "Open With" or default-app integration, and its menus live inside the window rather than in the macOS menu bar. The macOS app is not notarised. A physical IME, screen reader, display-scaling and long-session pass remains to be done; see the [manual checklist](docs/manual-checklist.md).

</details>

## Contributing and licence

Feedback, bug reports and ideas are welcome in [Issues](https://github.com/aaravchour/PromptPad/issues). If PromptPad helps you, a star helps other people find it.

Read [CONTRIBUTING.md](CONTRIBUTING.md) before changing editing, persistence or IPC code. The application source is [MIT licensed](LICENSE). Rust dependencies, the bundled SQLite and egui's fallback fonts keep their own licences; see [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md).
