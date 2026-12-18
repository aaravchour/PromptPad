# Architecture

PromptPad is one Rust binary built with eframe/egui (glow renderer), rusqlite with bundled SQLite, pulldown-cmark and rfd. It serves both as the app and as a short-lived command-line forwarder.

## Text and offsets

The live source of truth is `app::Doc::text`, one `String` per open prompt. Find (`find.rs`), the outline and section moves (`outline.rs`), the caret saved in SQLite and every saved byte use UTF-8 byte offsets. egui's `TextEdit` cursor counts chars, so `text::char_to_byte` and `text::byte_to_char` convert at that boundary. A file whose line endings are CRLF throughout is edited as LF and converted back by `Doc::disk_text()` on save, so saving it unchanged reproduces the original bytes. A file with mixed endings keeps its `\r` characters in the buffer and is saved as edited. Find matches are recomputed only when the document revision, query, options or scope change; the list is capped at 10,000 matches.

## Window

`view.rs` draws the frame each repaint. The macOS window uses a full-size content view with a hidden title bar, so the system traffic lights sit inside PromptPad's own 46-point header; native move, resize, full screen and window snapping still apply. The header holds the library toggle, the document title (click to switch prompts), the Write / Preview / Split switcher and a `⋯` menu. Below it, banners appear only when they need action: a waiting `--wait` caller (**Save and return** and **Cancel**) and an external file change (**Reload from disk** and **Keep my version**). A tab strip appears only when more than one prompt is open. The status bar always shows save state (saved to file, unsaved changes, or backed up locally only), line and column, words and characters. Transient results appear as toasts that do not move the layout.

`library.rs` is a resizable side panel (240 to 460 points, width saved) inside the same window, with search, All / Prompts / Templates / Starred filters, folders and context menus. Its lists are refreshed from SQLite only when marked dirty, and queries are limited to 200 rows per kind. `dialogs.rs` draws in-window modals (command palette, outline, snippets, checkpoints with a side-by-side comparison, agent files, input, confirm, save conflict) with keyboard navigation.

`app::commands()` is the only list of commands. The `⋯` menu, the command palette and keyboard shortcuts are all generated from it, and a unit test checks that no two commands share a shortcut. Native file dialogs come from rfd.

The editor uses a cached layouter: `markdown::highlight` builds a coloured `LayoutJob` line by line (headings, quotes, lists, rules, fenced and inline code, emphasis, links, find matches), and egui reuses the galley until the text or style changes. Preview parses the live text with pulldown-cmark into blocks and draws them natively. Images are shown as `[image: alt]` and never loaded, and links are not followed. Split view lays the editor and preview side by side.

Theme colours live in `theme.rs`. Light and dark palettes are installed once and egui follows the system appearance unless the user picks one. On macOS the San Francisco system fonts are loaded from `/System/Library/Fonts`, with egui's embedded fonts as fallback for missing glyphs.

The app icon is a Markdown `#` beside a text caret. `assets/PromptPad.icon` is the layered Icon Composer source: `scripts/package-macos.sh` compiles it with Xcode's `actool` into `Assets.car`, which macOS 26 and later draw as a Liquid Glass icon that follows light, dark and tinted appearances, plus `PromptPad.icns` for older systems. Without Xcode 26 or later the script copies the checked-in `assets/PromptPad.icns`, a static render of the same icon. Windows and Linux use `assets/icon-256.png`, rendered from the flat `assets/icon.svg`, as the window icon; on macOS no window icon is set, so the bundle icon stays in the Dock.

## Files

`fileio.rs` validates UTF-8 without NUL, strips and remembers a UTF-8 BOM, and hashes the raw bytes with SHA-256. Saving refuses symbolic-link and read-only destinations, checks the expected disk hash, writes a temporary file in the same directory, checks the hash again immediately before the rename, and renames over the target. A concurrent writer can still race after that final check; there is no cross-process file lock. The open documents' modification time and size are polled every 1.5 seconds and confirmed by hash before the external-change banner appears.

## Storage

`store.rs` keeps the SQLite schema of the earlier Qt release (version 2): drafts with caret and tab order, folders, templates, up to 20 checkpoints per draft, and snippets. Opening runs `PRAGMA quick_check` and refuses a database from a newer version. A raw `recovery/<id>.md` file per modified or unnamed draft gives a readable fallback if the database is damaged. Settings are JSON in `settings.json` in the profile. The profile is `$PROMPTPAD_PROFILE_DIR`, or the platform data directory plus `PromptPad/PromptPad`, the same location Qt used, so existing drafts open unchanged. Files are created with owner-only permissions on Unix. There is one SQLite connection, on the UI thread.

## Hand-off

`ipc.rs` listens on a Unix socket in the temporary directory, named from the user ID and a hash of the profile path, with owner-only permissions. Frames are a 4-byte big-endian length followed by JSON (`{cmd, path, id}` answered by `{id, status, message}`), capped at 64 KiB, and the commands are limited to activate, new, open and wait. Each connection has its own thread. A wait request is answered `accepted`, then held until its document is saved and returned (`ok`) or closed (`cancelled`); if the caller disconnects first, the document's waiter is cleared. There is no HTTP service, helper process or arbitrary command channel. Windows has no single-instance channel yet: each launch is its own window, and `--wait` applies only to the launching process.

## Agent files

`agents.rs` lists the Markdown instruction files of locally installed coding agents from a fixed table of known folders under the home directory, plus folders the user adds. It only reads directory listings, skips hidden folders, symlinked folders, `node_modules`, `__pycache__` and virtual environments, and caps each agent at 400 files and six levels. Agent files open through the normal path, so saving them uses the same atomic, conflict-checked write.

## Platform gaps

winit does not expose the macOS open-documents Apple Event, so Finder double-click, Open With and default-app registration are not implemented. Menus are drawn in the window; winit's default macOS menu keeps `Cmd+H`, `Cmd+Q` and `Cmd+M`. The editor has no code folding, multiple carets or line numbers.
