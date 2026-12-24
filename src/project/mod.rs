pub mod cargo;
pub mod go;
pub mod helm;
pub mod inline_image;
pub mod kustomization;
pub mod npm;
pub mod plain;
pub mod python;

use anyhow::Result;
use std::path::Path;

use crate::version::AnnoVer;

pub trait ProjectFile: std::fmt::Debug {
    fn path(&self) -> &Path;
    fn current_version(&self) -> Result<Option<AnnoVer>>;
    fn update_version(&self, version: &AnnoVer) -> Result<()>;
}

/// How deep to look for conventional project files.
const MAX_PROJECT_DEPTH: usize = 3;

/// Detect all known project files under `dir` and return updaters for each.
///
/// `images` is a list of container image names (e.g. `ghcr.io/owner/app`) whose
/// inline `image: <name>:<tag>` references in YAML files should also be updated.
///
/// Conventional files are found up to 3 levels deep; image references at any
/// depth, since manifests often sit in nested overlays. Respects `.gitignore` files at each level, skips
/// hidden directories, and hard-blocks known dependency trees (node_modules,
/// target, vendor) as a safety net for projects that don't gitignore them.
pub fn detect_all(dir: &Path, images: &[String]) -> Vec<Box<dyn ProjectFile>> {
    let mut files: Vec<Box<dyn ProjectFile>> = Vec::new();

    let image_patterns: Vec<regex::Regex> = images
        .iter()
        .map(|image| inline_image::image_pattern(image))
        .collect();
    let max_depth = if images.is_empty() {
        Some(MAX_PROJECT_DEPTH)
    } else {
        None
    };

    let walker = ignore::WalkBuilder::new(dir)
        .max_depth(max_depth)
        .hidden(true)
        .filter_entry(|e| {
            if e.file_type().map(|t| t.is_dir()).unwrap_or(false) {
                let name = e.file_name().to_str().unwrap_or("");
                !matches!(name, "node_modules" | "target" | "vendor")
            } else {
                true
            }
        })
        .build();

    for result in walker {
        let entry = match result {
            Ok(e) if e.file_type().map(|t| t.is_file()).unwrap_or(false) => e,
            _ => continue,
        };
        let depth = entry.depth();
        let path = entry.into_path();

        if !image_patterns.is_empty() && is_yaml(&path) {
            if let Ok(content) = std::fs::read_to_string(&path) {
                let matched: Vec<_> = image_patterns
                    .iter()
                    .filter(|re| re.is_match(&content))
                    .cloned()
                    .collect();
                if !matched.is_empty() {
                    files.push(Box::new(inline_image::InlineImageFile::new(
                        path.clone(),
                        matched,
                    )));
                }
            }
        }

        if depth > MAX_PROJECT_DEPTH {
            continue;
        }
        let name = match path.file_name().and_then(|n| n.to_str()) {
            Some(n) => n,
            None => continue,
        };

        match name {
            "Cargo.toml" if !cargo::CargoFile::is_virtual(&path) => {
                let lock = cargo::CargoLockFile::find(&path, dir);
                files.push(Box::new(cargo::CargoFile::new(path)));
                if let Some(lock) = lock {
                    files.push(Box::new(lock));
                }
            }
            "package.json" => files.push(Box::new(npm::NpmFile::new(path))),
            "pyproject.toml" => files.push(Box::new(python::PythonFile::new(path))),
            "Chart.yaml" => files.push(Box::new(helm::HelmFile::new(path))),
            "VERSION" => files.push(Box::new(plain::PlainFile::new(path))),
            "kustomization.yaml" => {
                if std::fs::read_to_string(&path)
                    .map(|c| c.contains("newTag:"))
                    .unwrap_or(false)
                {
                    files.push(Box::new(kustomization::KustomizationFile::new(path)));
                }
            }
            _ => {
                if path.extension().and_then(|e| e.to_str()) == Some("go")
                    && go::is_version_file(&path)
                {
                    files.push(Box::new(go::GoFile::new(path)));
                }
            }
        }
    }

    files
}

fn is_yaml(path: &Path) -> bool {
    matches!(
        path.extension().and_then(|e| e.to_str()),
        Some("yaml" | "yml")
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    const MANIFEST: &str = "image: ghcr.io/owner/app:2026.1\nimage: ghcr.io/owner/web:2026.1\n";

    /// Create `files` in a temp dir and return the relative paths detected.
    fn detect(files: &[(&str, &str)], images: &[&str]) -> Vec<String> {
        let dir = tempfile::tempdir().unwrap();
        for (name, content) in files {
            let path = dir.path().join(name);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, content).unwrap();
        }
        let images: Vec<String> = images.iter().map(|s| s.to_string()).collect();
        let mut found: Vec<String> = detect_all(dir.path(), &images)
            .iter()
            .map(|f| {
                let rel = f.path().strip_prefix(dir.path()).unwrap();
                rel.to_str().unwrap().to_string()
            })
            .collect();
        found.sort();
        found
    }

    #[test]
    fn ignores_inline_images_unless_configured() {
        assert!(detect(&[("deploy.yaml", MANIFEST)], &[]).is_empty());
        assert!(detect(&[("deploy.yaml", MANIFEST)], &["ghcr.io/owner/other"]).is_empty());
    }

    #[test]
    fn finds_inline_images_at_any_depth_once_per_file() {
        let files = [
            ("deploy.yml", MANIFEST),
            ("k8s/overlays/prod/eu/deploy.yaml", MANIFEST),
            ("node_modules/x/deploy.yaml", MANIFEST),
            ("notes.txt", MANIFEST),
        ];
        assert_eq!(
            detect(&files, &["ghcr.io/owner/app", "ghcr.io/owner/web"]),
            ["deploy.yml", "k8s/overlays/prod/eu/deploy.yaml"]
        );
    }

    #[test]
    fn skips_virtual_workspace_manifest() {
        let files = [
            ("Cargo.toml", "[workspace]\nmembers = [\"a\"]\n"),
            ("a/Cargo.toml", "[package]\nname = \"a\"\n"),
        ];
        assert_eq!(detect(&files, &[]), ["a/Cargo.toml"]);
    }

    #[test]
    fn images_do_not_deepen_project_file_search() {
        let files = [("a/b/VERSION", "2026.1"), ("a/b/c/VERSION", "2026.1")];
        assert_eq!(detect(&files, &["ghcr.io/owner/app"]), ["a/b/VERSION"]);
        assert_eq!(detect(&files, &[]), ["a/b/VERSION"]);
    }
}
