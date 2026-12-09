//! # serum-skills
//!
//! `SKILL.md` and skill-bundle handling for skill-aware assessment.
//!
//! A **Skill** is a capability bundle in the native Claude `SKILL.md` format:
//! YAML frontmatter carrying `name` + `description`, a markdown body, and
//! optional bundled files. This crate parses that format into the shared
//! [`serum_core::Skill`] type and loads a whole bundle directory. It is kept
//! deliberately light — a frontmatter split plus a YAML read, no markdown
//! rendering.

use std::fs;
use std::path::{Path, PathBuf};

use serum_core::Skill;
use thiserror::Error;

/// Errors from parsing or loading a skill.
#[derive(Debug, Error)]
pub enum SkillError {
    /// The document had no `--- … ---` YAML frontmatter block.
    #[error("SKILL.md is missing YAML frontmatter (expected a leading `---` block)")]
    MissingFrontmatter,

    /// A required frontmatter field was absent.
    #[error("SKILL.md frontmatter is missing required field `{0}`")]
    MissingField(&'static str),

    /// The frontmatter was not valid YAML.
    #[error("invalid YAML frontmatter: {0}")]
    Yaml(String),

    /// Filesystem error while loading a skill or bundle.
    #[error("io error at {path}: {source}")]
    Io {
        /// The path being accessed.
        path: String,
        /// The underlying error.
        source: std::io::Error,
    },
}

/// Split a `SKILL.md` document into its raw frontmatter and body.
///
/// Frontmatter is the text between a leading `---` line and the next `---` line.
fn split_frontmatter(content: &str) -> Option<(&str, &str)> {
    let rest = content.strip_prefix("---")?;
    // Require the delimiter to be followed by a newline (not `---extra`).
    let rest = rest
        .strip_prefix('\n')
        .or_else(|| rest.strip_prefix("\r\n"))?;
    // Find the closing delimiter at the start of a line.
    let mut search_start = 0;
    while let Some(idx) = rest[search_start..].find("---") {
        let abs = search_start + idx;
        let at_line_start = abs == 0 || rest.as_bytes()[abs - 1] == b'\n';
        if at_line_start {
            let front = &rest[..abs];
            let after = &rest[abs + 3..];
            let body = after
                .strip_prefix('\n')
                .or_else(|| after.strip_prefix("\r\n"))
                .unwrap_or(after);
            return Some((front, body));
        }
        search_start = abs + 3;
    }
    None
}

/// Parse a `SKILL.md` document into a [`Skill`].
///
/// ```
/// # use serum_skills::parse_skill;
/// let src = "---\nname: commit\ndescription: Save my changes\n---\n# Commit\nBody text.";
/// let skill = parse_skill(src).unwrap();
/// assert_eq!(skill.name, "commit");
/// assert_eq!(skill.description, "Save my changes");
/// assert!(skill.body.contains("Body text."));
/// ```
pub fn parse_skill(content: &str) -> Result<Skill, SkillError> {
    let (front, body) = split_frontmatter(content).ok_or(SkillError::MissingFrontmatter)?;

    let docs = yaml_rust2::YamlLoader::load_from_str(front)
        .map_err(|e| SkillError::Yaml(e.to_string()))?;
    let doc = docs.first().ok_or(SkillError::MissingFrontmatter)?;

    let name = doc["name"]
        .as_str()
        .ok_or(SkillError::MissingField("name"))?
        .to_string();
    let description = doc["description"]
        .as_str()
        .ok_or(SkillError::MissingField("description"))?
        .to_string();

    Ok(Skill {
        name,
        description,
        body: body.trim_end().to_string(),
        path: None,
    })
}

/// Load and parse a `SKILL.md` file from disk, recording its path.
pub fn load_skill(path: impl AsRef<Path>) -> Result<Skill, SkillError> {
    let path = path.as_ref();
    let content = fs::read_to_string(path).map_err(|source| SkillError::Io {
        path: path.display().to_string(),
        source,
    })?;
    let mut skill = parse_skill(&content)?;
    skill.path = Some(path.display().to_string());
    Ok(skill)
}

/// A skill bundle: a `SKILL.md` plus any sibling files bundled alongside it.
#[derive(Debug, Clone)]
pub struct Bundle {
    /// The parsed skill.
    pub skill: Skill,
    /// The bundle root directory.
    pub root: PathBuf,
    /// Paths of bundled files other than `SKILL.md`.
    pub files: Vec<PathBuf>,
}

/// Load a skill bundle from a directory containing a `SKILL.md`.
pub fn load_bundle(dir: impl AsRef<Path>) -> Result<Bundle, SkillError> {
    let dir = dir.as_ref();
    let skill_path = dir.join("SKILL.md");
    let skill = load_skill(&skill_path)?;

    let mut files = Vec::new();
    let entries = fs::read_dir(dir).map_err(|source| SkillError::Io {
        path: dir.display().to_string(),
        source,
    })?;
    for entry in entries.flatten() {
        let p = entry.path();
        if p.is_file() && p.file_name().is_some_and(|n| n != "SKILL.md") {
            files.push(p);
        }
    }
    files.sort();

    Ok(Bundle {
        skill,
        root: dir.to_path_buf(),
        files,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    #[test]
    fn parses_basic_frontmatter() {
        let src = "---\nname: review\ndescription: Review a diff\n---\nBody.";
        let skill = parse_skill(src).unwrap();
        assert_eq!(skill.name, "review");
        assert_eq!(skill.description, "Review a diff");
        assert_eq!(skill.body, "Body.");
    }

    #[test]
    fn parses_quoted_and_multiword() {
        let src = "---\nname: commit\ndescription: \"Save my changes, please\"\n---\n# H\n";
        let skill = parse_skill(src).unwrap();
        assert_eq!(skill.description, "Save my changes, please");
    }

    #[test]
    fn rejects_missing_frontmatter() {
        assert!(matches!(
            parse_skill("no frontmatter here"),
            Err(SkillError::MissingFrontmatter)
        ));
    }

    #[test]
    fn rejects_missing_name() {
        let src = "---\ndescription: only desc\n---\nbody";
        assert!(matches!(
            parse_skill(src),
            Err(SkillError::MissingField("name"))
        ));
    }

    #[test]
    fn loads_bundle_from_disk() {
        let dir = tempfile::tempdir().unwrap();
        let mut f = fs::File::create(dir.path().join("SKILL.md")).unwrap();
        write!(f, "---\nname: t\ndescription: d\n---\nbody").unwrap();
        fs::write(dir.path().join("helper.py"), "print(1)").unwrap();

        let bundle = load_bundle(dir.path()).unwrap();
        assert_eq!(bundle.skill.name, "t");
        assert_eq!(bundle.files.len(), 1);
        assert!(bundle.skill.path.is_some());
    }
}
