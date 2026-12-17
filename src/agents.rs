//! Finds the Markdown files that locally installed coding agents read as
//! instructions (global rules, personas, memories, sub-agents, commands and
//! skills) so they can be opened and edited like any other prompt.
//! Detection is read-only: nothing is created or changed until the user saves.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

const MAX_FILES_PER_AGENT: usize = 400;
const MAX_DEPTH: usize = 6;

#[derive(Clone, Debug)]
pub struct AgentFile {
    pub path: PathBuf,
    /// Shown in the UI, relative to the agent root, with `/` separators.
    pub relative_path: String,
    /// False for a well-known file the agent would read but that does not exist yet.
    pub exists: bool,
}

#[derive(Clone, Debug)]
pub struct Agent {
    pub id: String,
    pub name: String,
    pub root: PathBuf,
    pub custom: bool,
    pub files: Vec<AgentFile>,
}

pub struct Definition {
    pub id: &'static str,
    pub name: &'static str,
    /// Relative to the home directory.
    pub root: &'static str,
    /// Offered even when missing, so they can be created.
    pub primary_files: &'static [&'static str],
    /// (relative path, recursive). An empty path means the root itself.
    pub locations: &'static [(&'static str, bool)],
}

pub const DEFINITIONS: &[Definition] = &[
    Definition {
        id: "claude-code",
        name: "Claude Code",
        root: ".claude",
        primary_files: &["CLAUDE.md"],
        locations: &[("", false), ("agents", true), ("commands", true), ("skills", true), ("output-styles", true)],
    },
    Definition {
        id: "codex",
        name: "Codex",
        root: ".codex",
        primary_files: &["AGENTS.md"],
        locations: &[("", false), ("prompts", true), ("skills", true)],
    },
    Definition {
        id: "hermes",
        name: "Hermes Agent",
        root: ".hermes",
        primary_files: &["SOUL.md", "memories/MEMORY.md", "memories/USER.md"],
        locations: &[("", false), ("memories", true), ("skills", true)],
    },
    Definition {
        id: "gemini",
        name: "Gemini CLI",
        root: ".gemini",
        primary_files: &["GEMINI.md"],
        locations: &[("", false)],
    },
    Definition {
        id: "cursor",
        name: "Cursor",
        root: ".cursor",
        primary_files: &[],
        locations: &[("rules", true), ("commands", true), ("agents", true)],
    },
    Definition {
        id: "opencode",
        name: "OpenCode",
        root: ".config/opencode",
        primary_files: &["AGENTS.md"],
        locations: &[("", false), ("agent", true), ("agents", true), ("command", true), ("commands", true)],
    },
    Definition {
        id: "amp",
        name: "Amp",
        root: ".config/amp",
        primary_files: &["AGENTS.md"],
        locations: &[("", false)],
    },
    Definition {
        id: "windsurf",
        name: "Windsurf",
        root: ".codeium/windsurf",
        primary_files: &["memories/global_rules.md"],
        locations: &[("memories", true)],
    },
    Definition {
        id: "qwen",
        name: "Qwen Code",
        root: ".qwen",
        primary_files: &["QWEN.md"],
        locations: &[("", false), ("agents", true), ("commands", true)],
    },
    Definition {
        id: "kiro",
        name: "Kiro",
        root: ".kiro",
        primary_files: &[],
        locations: &[("steering", true), ("agents", true)],
    },
    Definition {
        id: "cline",
        name: "Cline",
        root: "Documents/Cline",
        primary_files: &[],
        locations: &[("Rules", true), ("Workflows", true)],
    },
];

pub fn is_markdown(file_name: &str) -> bool {
    let lower = file_name.to_lowercase();
    lower.ends_with(".md") || lower.ends_with(".markdown") || lower.ends_with(".mdc")
}

fn skipped_directory(name: &str) -> bool {
    name.starts_with('.') || matches!(name, "node_modules" | "__pycache__" | "venv")
}

fn relative(root: &Path, path: &Path) -> Option<String> {
    let rel = path.strip_prefix(root).ok()?;
    let parts: Vec<String> = rel.components().map(|c| c.as_os_str().to_string_lossy().into_owned()).collect();
    if parts.is_empty() || parts.iter().any(|p| p == "..") {
        return None;
    }
    Some(parts.join("/"))
}

fn add_file(found: &mut BTreeMap<String, AgentFile>, root: &Path, path: &Path, exists: bool) {
    if found.len() >= MAX_FILES_PER_AGENT {
        return;
    }
    let Some(rel) = relative(root, path) else { return };
    found.entry(rel.clone()).and_modify(|f| f.exists |= exists).or_insert(AgentFile {
        path: path.to_path_buf(),
        relative_path: rel,
        exists,
    });
}

fn scan_folder(found: &mut BTreeMap<String, AgentFile>, root: &Path, folder: &Path, recursive: bool, depth: usize) {
    if found.len() >= MAX_FILES_PER_AGENT {
        return;
    }
    let Ok(entries) = fs::read_dir(folder) else { return };
    let mut files = Vec::new();
    let mut dirs = Vec::new();
    for entry in entries.flatten() {
        let Ok(kind) = entry.file_type() else { continue };
        let name = entry.file_name().to_string_lossy().into_owned();
        if kind.is_symlink() {
            // Follow symlinked files but never symlinked folders.
            if entry.path().is_file() && is_markdown(&name) {
                files.push(entry.path());
            }
        } else if kind.is_file() && is_markdown(&name) {
            files.push(entry.path());
        } else if kind.is_dir() && !skipped_directory(&name) {
            dirs.push(entry.path());
        }
    }
    files.sort();
    dirs.sort();
    for file in files {
        add_file(found, root, &file, true);
    }
    if recursive && depth < MAX_DEPTH {
        for dir in dirs {
            scan_folder(found, root, &dir, true, depth + 1);
        }
    }
}

fn sorted(found: BTreeMap<String, AgentFile>) -> Vec<AgentFile> {
    let mut files: Vec<AgentFile> = found.into_values().collect();
    // Top-level files first, then folders, each alphabetically.
    files.sort_by(|a, b| {
        let a_top = !a.relative_path.contains('/');
        let b_top = !b.relative_path.contains('/');
        b_top.cmp(&a_top).then_with(|| a.relative_path.to_lowercase().cmp(&b.relative_path.to_lowercase()))
    });
    files
}

pub fn scan(definition: &Definition, home: &Path) -> Agent {
    let root = home.join(definition.root);
    let mut agent = Agent {
        id: definition.id.into(),
        name: definition.name.into(),
        root: root.clone(),
        custom: false,
        files: Vec::new(),
    };
    if !root.is_dir() {
        return agent;
    }
    let mut found = BTreeMap::new();
    for primary in definition.primary_files {
        let path = root.join(primary);
        let exists = path.is_file();
        add_file(&mut found, &root, &path, exists);
    }
    for (location, recursive) in definition.locations {
        let path = if location.is_empty() { root.clone() } else { root.join(location) };
        if path.is_file() {
            if is_markdown(&path.file_name().unwrap_or_default().to_string_lossy()) {
                add_file(&mut found, &root, &path, true);
            }
        } else if path.is_dir() {
            scan_folder(&mut found, &root, &path, *recursive, 0);
        }
    }
    agent.files = sorted(found);
    agent
}

/// Every agent whose folder exists under `home`, plus each custom folder (scanned recursively).
pub fn detect(home: &Path, custom_folders: &[PathBuf]) -> Vec<Agent> {
    let mut agents: Vec<Agent> =
        DEFINITIONS.iter().filter(|d| home.join(d.root).is_dir()).map(|d| scan(d, home)).collect();
    for folder in custom_folders {
        if !folder.is_dir() {
            continue;
        }
        let mut found = BTreeMap::new();
        scan_folder(&mut found, folder, folder, true, 0);
        agents.push(Agent {
            id: format!("custom:{}", folder.display()),
            name: folder
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_else(|| folder.display().to_string()),
            root: folder.clone(),
            custom: true,
            files: sorted(found),
        });
    }
    agents
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_known_and_missing_primary_files() {
        let home = std::env::temp_dir().join(format!("promptpad-agents-{}", uuid::Uuid::new_v4().simple()));
        fs::create_dir_all(home.join(".claude/agents/nested")).unwrap();
        fs::create_dir_all(home.join(".claude/node_modules")).unwrap();
        fs::write(home.join(".claude/agents/nested/reviewer.md"), "x").unwrap();
        fs::write(home.join(".claude/agents/notes.txt"), "x").unwrap();
        fs::write(home.join(".claude/node_modules/skip.md"), "x").unwrap();
        fs::write(home.join(".claude/settings.md"), "x").unwrap();
        fs::create_dir_all(home.join(".hermes")).unwrap();
        let agents = detect(&home, &[]);
        let claude = agents.iter().find(|a| a.id == "claude-code").unwrap();
        let paths: Vec<_> = claude.files.iter().map(|f| (f.relative_path.as_str(), f.exists)).collect();
        assert_eq!(paths, vec![("CLAUDE.md", false), ("settings.md", true), ("agents/nested/reviewer.md", true)]);
        let hermes = agents.iter().find(|a| a.id == "hermes").unwrap();
        assert_eq!(hermes.files.len(), 3);
        assert!(hermes.files.iter().all(|f| !f.exists));
        assert!(!agents.iter().any(|a| a.id == "codex"));
        fs::remove_dir_all(home).unwrap();
    }

    #[test]
    fn markdown_suffixes() {
        assert!(is_markdown("RULES.MD"));
        assert!(is_markdown("a.mdc"));
        assert!(!is_markdown("a.txt"));
    }
}
