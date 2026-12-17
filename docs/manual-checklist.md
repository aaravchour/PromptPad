# Native manual verification checklist

Automated tests (`cargo test`) cover the file, storage, search, outline and IPC layers without a window. Before distributing on each platform, complete and record these checks with a physical display and its native input methods:

- Open a new draft and type immediately without clicking. Check the hint text, the absence of a tab strip, and that the status bar reads "New draft". Click into wrapped paragraphs, drag across wraps, double-click words, triple-click lines, undo and redo, and drag-select beyond the viewport. Resize the window and check the caret and selection.
- Compose Chinese, Japanese and Korean text with a system IME. Commit and cancel composition, then undo. Try emoji and combining accents. Check the text and caret after saving and reopening. Test Arabic and Hebrew separately; egui's bidirectional support is limited.
- Use the keyboard only: open the library with `Cmd+.`, search and open an item, open the command palette (`Shift+Cmd+P`), the outline (`Shift+Cmd+O`), quick switch (`Cmd+K`) and Agent files (`Shift+Cmd+A`); move with the arrow keys, confirm with Return and close with Escape. In Find, toggle the Aa, Word, .* and In-selection chips, step with `Cmd+G`, and press Escape to return to the editor. Switch Write, Preview and Split with `Alt+Cmd+1/2/3`. Confirm focus is visible in light and dark appearance.
- Drag the header to move the window and double-click it to zoom; resize from every edge and corner; enter and leave full screen. Check that the traffic lights stay vertically centred in the header. Toggle and resize the library; quit and relaunch to check the saved window size, position and library width.
- Test folder creation, rename and removal; prompt move, star, duplicate and delete; library search across content; template creation and opening; and that editing a prompt made from a template leaves the template unchanged.
- Right-click inside a selection. Apply bold, italic, underline, code and each Turn into option, then undo each. Switch to Preview and confirm underline renders without changing the source.
- With a screen reader, inspect names, caret and selection announcements, modal focus order, toasts and the outline. egui's AccessKit support is partial; record the gaps.
- Set 100%, 150% and 200% scaling where available. Resize to the minimum width, then toggle Comfortable writing width at a wide size. Check that modals, the find bar and native file dialogs fit.
- Save a CRLF file with a BOM after changing one line; compare the bytes and reopen. Trigger read-only and external-change save errors and check the wording. Change an open file in another editor and check the banner's Reload and Keep options and the conflict dialog's four choices. Drop a Markdown file onto the window.
- Copy entire prompt while Preview is active and paste it into a plain-text app; compare with the source, allowing for clipboard newline conversion.
- Check Preview and Split with code fences, tables, task lists, Unicode, links and long documents. Confirm images show as placeholders, links do nothing, and the source, undo and selection are unchanged.
- Start two separate `--wait` callers for different paths; cancel one and Save and return the other. Try spaces and Unicode in paths and a same-file collision. Confirm only the right caller exits with status 0, and that the cancelled one exits with status 2. Kill a waiting caller and confirm its banner disappears.
- Open and close many long documents and type continuously for at least ten minutes while watching responsiveness and memory. Record OS, hardware, build and metric.

## Observed for 0.3.0 (Rust)

On macOS (Apple M5, Apple Silicon), `cargo test` passed all 28 tests and `cargo clippy --all-targets` reported no warnings. The release bundle launched with a temporary profile and synthetic prompts; the captures in `docs/screenshots/rust/` show the editor and library in light and dark appearance. A second launch with a file path forwarded to the running instance, which opened the file in a new tab and showed the tab strip; the forwarder exited with status 0.

Not yet done: a physical keyboard, pointer, IME, screen-reader, display-scaling, file-dialog and ten-minute editing pass; native Windows and Linux runs; and an interactive check of Preview, Split, find and replace, modals and the conflict flow on screen. The tests cover the logic behind those features, not their drawing.
