//! Platform specification — `fic.toml` in the project source directory.
//!
//! Declares, per target platform, the kernel entry points that processes
//! may bind to with `@bind(platform.entry)`:
//!
//! ```toml
//! [platform.microkit]
//! entrypoints = ["init", "notified", "protected"]
//!
//! [platform.cheri]
//! entrypoints = ["init", "interrupt_handler", "syscall_handler"]
//! ```
//!
//! The active platform is selected per build with `--platform <NAME>`
//! (`fire` forwards `[run.target] platform` from `project.toml`). Adding a
//! platform is a TOML edit, not a compiler change.

use std::collections::HashMap;
use std::path::Path;

use anyhow::{Context, Result};
use serde::Deserialize;

/// Parsed `fic.toml`.
#[derive(Debug, Default, Deserialize)]
pub struct PlatformSpec {
    /// `[platform.<name>]` sections, keyed by platform name.
    #[serde(default)]
    pub platform: HashMap<String, Platform>,
}

/// One `[platform.<name>]` section.
#[derive(Debug, Deserialize)]
pub struct Platform {
    /// Entry point names the kernel calls into a PD on this platform.
    pub entrypoints: Vec<String>,
}

impl PlatformSpec {
    /// Look up an entry point: does `platform` declare `entry`?
    pub fn declares(&self, platform: &str, entry: &str) -> bool {
        self.platform
            .get(platform)
            .is_some_and(|p| p.entrypoints.iter().any(|e| e == entry))
    }
}

/// Load `<dir>/fic.toml` if present. `Ok(None)` when the file does not exist.
pub fn load(dir: &Path) -> Result<Option<PlatformSpec>> {
    let path = dir.join("fic.toml");
    if !path.exists() {
        return Ok(None);
    }
    let text = std::fs::read_to_string(&path)
        .with_context(|| format!("failed to read {}", path.display()))?;
    let spec: PlatformSpec =
        toml::from_str(&text).with_context(|| format!("invalid {}", path.display()))?;
    Ok(Some(spec))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_platform_sections() {
        let spec: PlatformSpec = toml::from_str(
            r#"
[platform.microkit]
entrypoints = ["init", "notified", "protected"]

[platform.cheri]
entrypoints = ["init", "interrupt_handler"]
"#,
        )
        .unwrap();
        assert!(spec.declares("microkit", "notified"));
        assert!(spec.declares("cheri", "interrupt_handler"));
        assert!(!spec.declares("microkit", "interrupt_handler"));
        assert!(!spec.declares("linux", "init"));
    }

    #[test]
    fn empty_spec_declares_nothing() {
        let spec: PlatformSpec = toml::from_str("").unwrap();
        assert!(!spec.declares("microkit", "init"));
    }
}
