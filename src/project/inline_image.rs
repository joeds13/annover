use anyhow::Result;
use regex::Regex;
use std::path::{Path, PathBuf};

use crate::version::AnnoVer;

use super::ProjectFile;

/// A YAML file that embeds a container image tag directly as `image: <name>:<tag>`.
///
/// Used when Kubernetes manifests (Deployments, StatefulSets, etc.) in the
/// application repo carry the image tag inline instead of using a Kustomize
/// `images:` / `newTag:` block.
///
/// Configured via `.annover.toml`:
/// ```toml
/// images = [
///   "ghcr.io/owner/app-backend",
///   "ghcr.io/owner/app-frontend",
/// ]
/// ```
///
/// Only literal tags are touched; templated ones such as
/// `app:{{ .Values.tag }}` or `app:${TAG}` are left alone.
#[derive(Debug)]
pub struct InlineImageFile {
    path: PathBuf,
    patterns: Vec<Regex>,
}

impl InlineImageFile {
    /// `patterns` come from [`image_pattern`], one per image to update.
    pub fn new(path: PathBuf, patterns: Vec<Regex>) -> Self {
        Self { path, patterns }
    }
}

/// Build the regex matching `<image>:<tag>`, capturing everything up to the tag
/// as `prefix` and the tag itself as `tag`.
///
/// The image must not be preceded by more of an image path, so `owner/app` does
/// not match inside `ghcr.io/owner/app`. A trailing `@sha256:…` digest is part of
/// the match, so it is dropped on update rather than left pinning the old image.
pub fn image_pattern(image: &str) -> Regex {
    Regex::new(&format!(
        r"(?m)(?P<prefix>(?:^|[^\w./-]){}:)(?P<tag>\w[\w.-]*)(?:@\w+:[0-9a-fA-F]+)?",
        regex::escape(image)
    ))
    .expect("an escaped image name is always a valid regex")
}

impl ProjectFile for InlineImageFile {
    fn path(&self) -> &Path {
        &self.path
    }

    fn current_version(&self) -> Result<Option<AnnoVer>> {
        let raw = std::fs::read_to_string(&self.path)?;
        Ok(self.patterns.iter().find_map(|re| {
            re.captures_iter(&raw)
                .find_map(|caps| AnnoVer::parse(&caps["tag"]))
        }))
    }

    fn update_version(&self, version: &AnnoVer) -> Result<()> {
        let mut content = std::fs::read_to_string(&self.path)?;
        let replacement = format!("${{prefix}}{version}");
        for re in &self.patterns {
            content = re.replace_all(&content, &replacement).into_owned();
        }
        std::fs::write(&self.path, content)?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::NamedTempFile;

    const BACKEND: &str = "ghcr.io/owner/app-backend";
    const FRONTEND: &str = "ghcr.io/owner/app-frontend";

    fn file(content: &str, images: &[&str]) -> (NamedTempFile, InlineImageFile) {
        let tmp = NamedTempFile::new().unwrap();
        std::fs::write(tmp.path(), content).unwrap();
        let patterns = images.iter().map(|i| image_pattern(i)).collect();
        let f = InlineImageFile::new(tmp.path().to_path_buf(), patterns);
        (tmp, f)
    }

    /// Bump `content` to 2026.4 and return the result.
    fn bump(content: &str, images: &[&str]) -> String {
        let (tmp, f) = file(content, images);
        f.update_version(&AnnoVer::parse("2026.4").unwrap())
            .unwrap();
        std::fs::read_to_string(tmp.path()).unwrap()
    }

    fn current(content: &str) -> Option<String> {
        let (_tmp, f) = file(content, &[BACKEND]);
        f.current_version().unwrap().map(|v| v.to_string())
    }

    #[test]
    fn updates_only_configured_images() {
        let content = "image: ghcr.io/owner/app-backend:2026.1\nimage: ghcr.io/owner/app-frontend:2026.1\nimage: redis:7\n";
        assert_eq!(
            bump(content, &[BACKEND]),
            "image: ghcr.io/owner/app-backend:2026.4\nimage: ghcr.io/owner/app-frontend:2026.1\nimage: redis:7\n"
        );
        assert_eq!(
            bump(content, &[BACKEND, FRONTEND]),
            "image: ghcr.io/owner/app-backend:2026.4\nimage: ghcr.io/owner/app-frontend:2026.4\nimage: redis:7\n"
        );
    }

    #[test]
    fn preserves_quotes_comments_and_line_endings() {
        assert_eq!(
            bump(
                "- image: \"ghcr.io/owner/app-backend:2026.1\" # app\r\n  x: 1",
                &[BACKEND]
            ),
            "- image: \"ghcr.io/owner/app-backend:2026.4\" # app\r\n  x: 1"
        );
    }

    #[test]
    fn drops_stale_digest() {
        assert_eq!(
            bump(
                "image: ghcr.io/owner/app-backend:2026.1@sha256:abc123\n",
                &[BACKEND]
            ),
            "image: ghcr.io/owner/app-backend:2026.4\n"
        );
    }

    #[test]
    fn leaves_templated_tags_alone() {
        for tag in ["{{ .Values.tag }}", "${TAG}"] {
            let content = format!("image: {BACKEND}:{tag}\n");
            assert_eq!(bump(&content, &[BACKEND]), content);
        }
    }

    #[test]
    fn requires_the_whole_image_name() {
        let content = "image: ghcr.io/owner/app-backend:2026.1\n";
        assert_eq!(bump(content, &["ghcr.io/owner/app"]), content);
        assert_eq!(bump(content, &["owner/app-backend"]), content);
    }

    #[test]
    fn current_version_reads_tag() {
        for image in [
            "ghcr.io/owner/app-backend:2026.3",
            "\"ghcr.io/owner/app-backend:2026.3\"",
            "'ghcr.io/owner/app-backend:2026.3'",
        ] {
            assert_eq!(
                current(&format!("image: {image}\n")).as_deref(),
                Some("2026.3")
            );
        }
        assert_eq!(current("image: ghcr.io/owner/app-backend:latest\n"), None);
    }
}
