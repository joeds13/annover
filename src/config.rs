use anyhow::{Context, Result};
use serde::Deserialize;
use std::path::{Path, PathBuf};

const CONFIG_FILE: &str = ".annover.toml";

#[derive(Debug, Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct AnnoVerConfig {
    /// Container image names whose inline `image: <name>:<tag>` references
    /// should be updated by `annover bump`.
    pub images: Vec<String>,
    pub deploy: Vec<DeployTarget>,
}

/// A gitops deploy target — maps an app name to the file and key to update.
#[derive(Debug, Deserialize)]
pub struct DeployTarget {
    /// Logical app name, matched by `annover deploy --app <name>`.
    pub app: String,
    /// Path (relative to repo root) of the file containing the version.
    pub file: PathBuf,
    /// The key whose value will be replaced (simple string match on the key name).
    pub key: String,
    /// Optional prefix prepended to the version string (e.g. `"v"` → `v2026.4`).
    #[serde(default)]
    pub prefix: String,
}

impl AnnoVerConfig {
    /// Load config from `.annover.toml` in `dir`, returning a default config if absent.
    pub fn load(dir: &Path) -> Result<Self> {
        let path = dir.join(CONFIG_FILE);
        if !path.exists() {
            return Ok(Self::default());
        }
        let raw = std::fs::read_to_string(&path)
            .with_context(|| format!("reading {}", path.display()))?;
        let cfg: Self =
            toml_edit::de::from_str(&raw).with_context(|| format!("parsing {}", path.display()))?;
        Ok(cfg)
    }

    pub fn deploy_target(&self, app: &str) -> Option<&DeployTarget> {
        self.deploy.iter().find(|t| t.app == app)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn load(content: &str) -> Result<AnnoVerConfig> {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join(CONFIG_FILE), content).unwrap();
        AnnoVerConfig::load(dir.path())
    }

    #[test]
    fn missing_file_is_default() {
        let dir = tempfile::tempdir().unwrap();
        assert!(AnnoVerConfig::load(dir.path()).unwrap().images.is_empty());
    }

    #[test]
    fn loads_images() {
        let cfg = load("images = [\"ghcr.io/owner/app\"]\n").unwrap();
        assert_eq!(cfg.images, ["ghcr.io/owner/app"]);
    }

    #[test]
    fn rejects_invalid_config() {
        assert!(load("images = [").is_err());
        assert!(load("images = \"ghcr.io/owner/app\"\n").is_err());
        assert!(load("image = [\"ghcr.io/owner/app\"]\n").is_err());
    }
}
