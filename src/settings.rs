//! User preferences, stored as JSON in the profile folder.

use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum ThemeMode {
    #[default]
    System,
    Light,
    Dark,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum ViewMode {
    #[default]
    Editor,
    Preview,
    Split,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub theme: ThemeMode,
    pub wrap: bool,
    pub comfortable_width: bool,
    pub font_size: f32,
    pub line_spacing: f32,
    pub monospace: bool,
    pub library_open: bool,
    pub library_width: f32,
    pub window_size: Option<[f32; 2]>,
    pub window_pos: Option<[f32; 2]>,
    pub custom_agent_folders: Vec<PathBuf>,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            theme: ThemeMode::System,
            wrap: true,
            comfortable_width: true,
            font_size: 15.0,
            line_spacing: 6.0,
            monospace: false,
            library_open: false,
            library_width: 300.0,
            window_size: None,
            window_pos: None,
            custom_agent_folders: Vec::new(),
        }
    }
}

impl Settings {
    fn path(profile: &Path) -> PathBuf {
        profile.join("settings.json")
    }

    pub fn load(profile: &Path) -> Settings {
        std::fs::read(Self::path(profile))
            .ok()
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
            .unwrap_or_default()
    }

    pub fn save(&self, profile: &Path) -> std::io::Result<()> {
        let bytes = serde_json::to_vec_pretty(self).unwrap_or_default();
        crate::fileio::write_private(&Self::path(profile), &bytes)
    }
}
