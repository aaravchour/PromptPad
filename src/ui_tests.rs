//! Headless UI tests: they drive the real `App` through egui_kittest, clicking
//! widgets by their accessible labels and typing through egui's input queue.
//!
//! Every test uses a temporary profile and synthetic prompt text. Set
//! `PROMPTPAD_UI_SHOTS=<dir>` to also render PNG screenshots (needs a GPU).

use crate::app::{App, Startup};
use crate::settings::ViewMode;
use crate::store::Store;
use crate::{ipc, text};
use egui::{Key, Modifiers};
use egui_kittest::Harness;
use egui_kittest::kittest::{Queryable, by};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::AtomicI32;

const PROMPT: &str = "# Refactor the parser\n\
\n\
Café notes: keep the parser small. The Parser API must not change.\n\
\n\
## Steps\n\
\n\
- Split the tokenizer from the parser\n\
- Add tests for **edge cases**\n\
\n\
```rust\n\
fn parse(input: &str) -> Ast { todo!() }\n\
```\n";

struct Fixture {
    dir: PathBuf,
    file: PathBuf,
}

impl Fixture {
    fn new() -> Fixture {
        let dir = std::env::temp_dir().join(format!("promptpad-ui-{}", uuid::Uuid::new_v4().simple()));
        std::fs::create_dir_all(dir.join("profile")).unwrap();
        let file = dir.join("refactor.md");
        std::fs::write(&file, PROMPT).unwrap();
        Fixture { dir, file }
    }

    fn harness(&self) -> Harness<'static, App> {
        let profile = self.dir.join("profile");
        let file = self.file.clone();
        Harness::builder().with_size(egui::vec2(980.0, 640.0)).with_max_steps(12).build_eframe(move |cc| {
            let store = Store::open(&profile).unwrap();
            let (_tx, events) = std::sync::mpsc::channel();
            let startup = Startup {
                command: ipc::Command::Open(file),
                profile,
                exit_code: Arc::new(AtomicI32::new(0)),
                events,
                server: None,
            };
            App::new(cc, store, startup)
        })
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

/// The app repaints for backups and toasts, so run a fixed number of frames.
fn settle(h: &mut Harness<'_, App>) {
    h.run_steps(4);
}

fn shot(h: &mut Harness<'_, App>, name: &str) {
    let Ok(dir) = std::env::var("PROMPTPAD_UI_SHOTS") else { return };
    let image = h.render().expect("render");
    image.save(PathBuf::from(dir).join(format!("{name}.png"))).unwrap();
}

fn doc_text(h: &Harness<'_, App>) -> String {
    h.state().docs[h.state().current].text.clone()
}

fn has_label(h: &Harness<'_, App>, label: &str) -> bool {
    h.query(by().label_contains(label)).is_some()
}

#[test]
fn preview_renders_markdown() {
    let fx = Fixture::new();
    let mut h = fx.harness();
    settle(&mut h);
    assert_eq!(h.state().view, ViewMode::Editor);
    shot(&mut h, "1-editor");

    h.get_by_label("Preview").click();
    settle(&mut h);
    assert_eq!(h.state().view, ViewMode::Preview);
    // Rendered blocks are labels: the heading text appears without its `#`.
    assert!(has_label(&h, "Refactor the parser"));
    assert!(!has_label(&h, "# Refactor"));
    assert!(has_label(&h, "Split the tokenizer"));
    assert!(has_label(&h, "fn parse(input"));
    // The editor is gone in Preview.
    assert!(h.query(by().role(egui::accesskit::Role::MultilineTextInput)).is_none());
    shot(&mut h, "2-preview");

    // The shortcut gets back to the editor.
    h.key_press_modifiers(Modifiers::COMMAND | Modifiers::ALT, Key::Num1);
    settle(&mut h);
    assert_eq!(h.state().view, ViewMode::Editor);
}

#[test]
fn split_shows_both_and_preview_follows_edits() {
    let fx = Fixture::new();
    let mut h = fx.harness();
    settle(&mut h);
    h.get_by_label("Split").click();
    settle(&mut h);
    assert_eq!(h.state().view, ViewMode::Split);
    let editor_rect = h.get(by().role(egui::accesskit::Role::MultilineTextInput)).rect();
    assert!(has_label(&h, "Split the tokenizer"));

    // Click into the editor, go to the end and type a new section.
    h.get(by().role(egui::accesskit::Role::MultilineTextInput)).click();
    settle(&mut h);
    h.key_press_modifiers(Modifiers::COMMAND, Key::ArrowDown);
    settle(&mut h);
    h.get(by().role(egui::accesskit::Role::MultilineTextInput)).type_text("\n## Rollout plan\n");
    settle(&mut h);
    assert!(doc_text(&h).contains("## Rollout plan"), "typed text reached the document");
    assert!(h.state().docs[h.state().current].dirty());
    // The preview side updates to show the new heading.
    let heading = h.get(by().label("Rollout plan"));
    assert!(heading.rect().left() >= editor_rect.right() - 1.0, "preview is to the right of the editor");
    shot(&mut h, "3-split-edited");
}

#[test]
fn find_counts_steps_and_selects_matches() {
    let fx = Fixture::new();
    let mut h = fx.harness();
    settle(&mut h);
    h.key_press_modifiers(Modifiers::COMMAND, Key::F);
    settle(&mut h);
    assert!(h.state().find.open);
    let query = h.get(by().role(egui::accesskit::Role::TextInput));
    assert!(query.is_focused(), "find field takes focus");
    query.type_text("parser");
    settle(&mut h);
    // "the parser", "the parser small", "Parser API", "from the parser".
    assert_eq!(h.state().find.matches.ranges.len(), 4);
    assert!(has_label(&h, "1 of 4"));
    let word_chip = h.get_by_label("Whole words only").rect();
    shot(&mut h, "4-find");

    h.key_press(Key::Enter);
    settle(&mut h);
    assert!(has_label(&h, "2 of 4"));
    // The editor selection is on the second match, in char indices despite the
    // multi-byte "é" before it.
    let doc = &h.state().docs[h.state().current];
    let (start, end) = h.state().find.matches.ranges[1];
    assert_eq!(&doc.text[start..end], "parser");
    let want = (text::byte_to_char(&doc.text, start), text::byte_to_char(&doc.text, end));
    assert_eq!(doc.selection, want);

    h.get_by_label("Previous match (⇧⌘G)").click();
    settle(&mut h);
    assert!(has_label(&h, "1 of 4"));

    // ⌘G and ⇧⌘G step forward and back (⇧⌘G must not be taken by ⌘G).
    h.key_press_modifiers(Modifiers::COMMAND, Key::G);
    settle(&mut h);
    h.key_press_modifiers(Modifiers::COMMAND, Key::G);
    settle(&mut h);
    assert!(has_label(&h, "3 of 4"));
    h.key_press_modifiers(Modifiers::COMMAND | Modifiers::SHIFT, Key::G);
    settle(&mut h);
    assert!(has_label(&h, "2 of 4"));

    h.get_by_label("Match case").click();
    settle(&mut h);
    assert_eq!(h.state().find.matches.ranges.len(), 3);

    h.get_by_label("Match case").click();
    settle(&mut h);
    h.get_by_label("Regular expression").click();
    settle(&mut h);
    h.get(by().role(egui::accesskit::Role::TextInput)).focus();
    settle(&mut h);
    h.key_press_modifiers(Modifiers::COMMAND, Key::A);
    h.get(by().role(egui::accesskit::Role::TextInput)).type_text("pars(");
    settle(&mut h);
    assert!(h.state().find.matches.error.is_some(), "a bad regex reports an error instead of matching");
    assert_eq!(h.get_by_label("Whole words only").rect(), word_chip, "option toggles stay put");
    shot(&mut h, "5-find-regex-error");

    h.key_press(Key::Escape);
    settle(&mut h);
    assert!(!h.state().find.open);
    assert_eq!(doc_text(&h), PROMPT, "find never edits the text");
}

#[test]
fn replace_all_rewrites_every_match() {
    let fx = Fixture::new();
    let mut h = fx.harness();
    settle(&mut h);
    h.key_press_modifiers(Modifiers::COMMAND | Modifiers::ALT, Key::F);
    settle(&mut h);
    assert!(h.state().find.replace);
    h.get_all(by().role(egui::accesskit::Role::TextInput)).next().unwrap().type_text("parser");
    settle(&mut h);
    let replace = h.get_all(by().role(egui::accesskit::Role::TextInput)).nth(1).expect("replace field");
    replace.focus();
    settle(&mut h);
    h.get_all(by().role(egui::accesskit::Role::TextInput)).nth(1).unwrap().type_text("reader");
    settle(&mut h);
    shot(&mut h, "6-replace");
    h.get_by_label("Replace all").click();
    settle(&mut h);
    let text = doc_text(&h);
    assert!(!text.to_lowercase().contains("parser"), "every match replaced: {text}");
    assert_eq!(text.matches("reader").count(), 4);
    assert!(text.starts_with("# Refactor the reader\n\nCafé notes"));
    // The file on disk is untouched until an explicit save.
    assert_eq!(std::fs::read_to_string(&fx.file).unwrap(), PROMPT);
}

/// Records the launch demo as PNG frames (30 fps) from the real app:
/// `PROMPTPAD_DEMO_DIR=<dir> cargo test record_demo -- --ignored`, then
/// `scripts/make-demo.sh` turns them into MP4 and GIF. Needs a GPU.
#[test]
#[ignore = "renders demo frames on request"]
fn record_demo() {
    let Ok(out) = std::env::var("PROMPTPAD_DEMO_DIR") else { return };
    let out = PathBuf::from(out);
    std::fs::create_dir_all(&out).unwrap();
    let dir = std::env::temp_dir().join(format!("promptpad-demo-{}", uuid::Uuid::new_v4().simple()));
    std::fs::create_dir_all(dir.join("profile")).unwrap();
    let file = dir.join("prompt.md");
    let profile = dir.join("profile");
    let wait = file.clone();
    let mut h = Harness::builder()
        .with_size(egui::vec2(1120.0, 700.0))
        .with_pixels_per_point(2.0)
        .with_theme(egui::Theme::Dark)
        .with_os(egui::os::OperatingSystem::Mac)
        .with_max_steps(12)
        .build_eframe(move |cc| {
            let store = Store::open(&profile).unwrap();
            let (_tx, events) = std::sync::mpsc::channel();
            let startup = Startup {
                command: ipc::Command::Wait(wait),
                profile,
                exit_code: Arc::new(AtomicI32::new(0)),
                events,
                server: None,
            };
            App::new(cc, store, startup)
        });
    let mut index = 0usize;
    let mut frame = |h: &mut Harness<'_, App>, copies: usize| {
        h.run_steps(3);
        let image = h.render().expect("render");
        let first = out.join(format!("app-{index:05}.png"));
        image.save(&first).unwrap();
        index += 1;
        for _ in 1..copies {
            std::fs::copy(&first, out.join(format!("app-{index:05}.png"))).unwrap();
            index += 1;
        }
    };

    h.remove_cursor();
    frame(&mut h, 30);
    h.get(by().role(egui::accesskit::Role::MultilineTextInput)).click();
    h.remove_cursor();
    frame(&mut h, 8);
    let prompt = "# Fix the flaky upload test\n\n\
The `upload_retries` test fails about 1 in 10 runs on CI.\n\n\
## Do\n\n\
- Find why the retry timer races the mock server\n\
- Fix the cause, not the timeout\n\
- Keep the public API unchanged\n\n\
## Done when\n\n\
- The test passes 50 runs in a row\n\
- `cargo test` is green\n";
    let chars: Vec<char> = prompt.chars().collect();
    for chunk in chars.chunks(4) {
        let text: String = chunk.iter().collect();
        h.get(by().role(egui::accesskit::Role::MultilineTextInput)).type_text(&text);
        frame(&mut h, if text.contains('\n') { 3 } else { 2 });
    }
    frame(&mut h, 30);

    h.get_by_label("Split").hover();
    frame(&mut h, 12);
    h.get_by_label("Split").click();
    frame(&mut h, 60);

    h.get_by_label_contains("Save and return").hover();
    frame(&mut h, 24);
    h.get_by_label_contains("Save and return").click();
    frame(&mut h, 6);
    h.remove_cursor();
    frame(&mut h, 45);
    assert_eq!(std::fs::read_to_string(&file).unwrap(), prompt, "the prompt was saved to the waiting file");
    drop(h);
    let _ = std::fs::remove_dir_all(&dir);
}
