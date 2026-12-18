//! PromptPad: a native, offline editor for prompts written for coding agents.
//!
//! Usage: `promptpad [--new | /path/to/file | --wait /path/to/file]`

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod agents;
mod app;
mod dialogs;
mod fileio;
mod find;
mod ipc;
mod library;
mod markdown;
mod outline;
mod settings;
mod store;
mod text;
mod theme;
mod view;
mod widgets;

#[cfg(test)]
mod ui_tests;

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicI32, Ordering};

const USAGE: &str = "Usage: promptpad [--new | /path/to/file | --wait /path/to/file]";

fn parse_args(args: &[String]) -> Option<ipc::Command> {
    // Older macOS releases add a process serial number argument on Finder launches.
    let args: Vec<&String> = args.iter().filter(|a| !a.starts_with("-psn_")).collect();
    match args.as_slice() {
        [] => Some(ipc::Command::Activate),
        [flag] if flag.as_str() == "--new" => Some(ipc::Command::New),
        [flag, path] if flag.as_str() == "--wait" => Some(ipc::Command::Wait(PathBuf::from(path))),
        [path] if !path.starts_with("--") => Some(ipc::Command::Open(PathBuf::from(path))),
        _ => None,
    }
}

/// The profile folder. Matches the Qt release's location so existing drafts open unchanged.
fn profile_dir() -> PathBuf {
    if let Some(dir) = std::env::var_os("PROMPTPAD_PROFILE_DIR") {
        return PathBuf::from(dir);
    }
    dirs::data_dir().unwrap_or_else(std::env::temp_dir).join("PromptPad").join("PromptPad")
}

#[cfg(unix)]
fn restrict_umask() {
    unsafe extern "C" {
        fn umask(mask: u32) -> u32;
    }
    // SAFETY: umask only changes this process's file-creation mask.
    unsafe {
        umask(0o077);
    }
}

#[cfg(not(unix))]
fn restrict_umask() {}

fn fatal(title: &str, message: &str) -> ! {
    eprintln!("PromptPad: {title}: {message}");
    rfd::MessageDialog::new().set_level(rfd::MessageLevel::Error).set_title(title).set_description(message).show();
    std::process::exit(1);
}

fn main() {
    restrict_umask();
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.iter().any(|a| a == "--help" || a == "-h") {
        println!("{USAGE}");
        return;
    }
    let Some(mut command) = parse_args(&args) else {
        eprintln!("{USAGE}");
        std::process::exit(2);
    };
    // Resolve relative paths against the caller's directory before handing them to another process.
    if let ipc::Command::Open(path) | ipc::Command::Wait(path) = &mut command {
        *path = fileio::canonical_or_absolute(path);
    }

    let profile = profile_dir();
    let endpoint = ipc::endpoint_name(&profile);
    if let ipc::Forward::Done(code, message) = ipc::forward_if_running(&endpoint, &command) {
        if let Some(message) = message {
            eprintln!("PromptPad: {message}");
        }
        std::process::exit(code);
    }

    let store = store::Store::open(&profile).unwrap_or_else(|e| fatal("Could not open local drafts", &e));
    let settings = settings::Settings::load(&profile);

    let (events_tx, events_rx) = std::sync::mpsc::channel();
    let repaint: Arc<std::sync::Mutex<Option<egui::Context>>> = Arc::default();
    let wake = {
        let repaint = repaint.clone();
        Arc::new(move || {
            if let Some(ctx) = repaint.lock().ok().and_then(|g| g.clone()) {
                ctx.request_repaint();
            }
        })
    };
    let server =
        ipc::start(&endpoint, events_tx, wake).unwrap_or_else(|e| fatal("Could not start the local launcher", &e));

    let exit_code = Arc::new(AtomicI32::new(0));
    let size = settings.window_size.map(|[w, h]| egui::vec2(w, h)).unwrap_or(egui::vec2(760.0, 620.0));
    let mut viewport = egui::ViewportBuilder::default()
        .with_title("PromptPad")
        .with_app_id("promptpad")
        .with_inner_size(size)
        .with_min_inner_size([420.0, 320.0])
        .with_drag_and_drop(true)
        .with_fullsize_content_view(true)
        .with_titlebar_shown(false)
        .with_title_shown(false);
    if let Some([x, y]) = settings.window_pos {
        viewport = viewport.with_position([x, y]);
    }
    // On macOS the bundle's Liquid Glass icon (assets/PromptPad.icon) is the app icon;
    // setting a window icon there would replace it in the Dock with a flat image.
    #[cfg(not(target_os = "macos"))]
    if let Ok(icon) = eframe::icon_data::from_png_bytes(include_bytes!("../assets/icon-256.png")) {
        viewport = viewport.with_icon(std::sync::Arc::new(icon));
    }
    let options = eframe::NativeOptions { viewport, centered: settings.window_pos.is_none(), ..Default::default() };

    let startup =
        app::Startup { command, profile, exit_code: exit_code.clone(), events: events_rx, server: Some(server) };
    let result = eframe::run_native(
        "PromptPad",
        options,
        Box::new(move |cc| {
            if let Ok(mut slot) = repaint.lock() {
                *slot = Some(cc.egui_ctx.clone());
            }
            Ok(Box::new(app::App::new(cc, store, startup)))
        }),
    );
    if let Err(e) = result {
        fatal("Could not open the window", &e.to_string());
    }
    std::process::exit(exit_code.load(Ordering::SeqCst));
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(list: &[&str]) -> Vec<String> {
        list.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn parses_command_lines() {
        assert_eq!(parse_args(&args(&[])), Some(ipc::Command::Activate));
        assert_eq!(parse_args(&args(&["-psn_0_123"])), Some(ipc::Command::Activate));
        assert_eq!(parse_args(&args(&["--new"])), Some(ipc::Command::New));
        assert_eq!(parse_args(&args(&["a.md"])), Some(ipc::Command::Open("a.md".into())));
        assert_eq!(parse_args(&args(&["--wait", "a.md"])), Some(ipc::Command::Wait("a.md".into())));
        assert_eq!(parse_args(&args(&["--wait"])), None);
        assert_eq!(parse_args(&args(&["--bogus"])), None);
        assert_eq!(parse_args(&args(&["a.md", "b.md"])), None);
    }
}
