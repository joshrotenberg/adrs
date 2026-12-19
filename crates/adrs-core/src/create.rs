//! Creating an ADR with its metadata, sections and links in one call, shared
//! by the CLI and the MCP server (#442).

use crate::{Adr, AdrLink, AdrStatus, BodySectionPatch, Error, LinkKind, Repository, Result};
use std::path::PathBuf;

/// Everything to set on a new ADR. Build one with [`NewAdr::new`] and the
/// setters, then pass it to [`Repository::create_new`].
///
/// ```no_run
/// use adrs_core::{NewAdr, Repository};
///
/// let repo = Repository::open(".")?;
/// let (adr, path) = repo.create_new(
///     &NewAdr::new("Use PostgreSQL")
///         .supersedes(2)
///         .context("We need a relational store."),
/// )?;
/// # Ok::<(), adrs_core::Error>(())
/// ```
#[derive(Debug, Clone, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct NewAdr {
    /// Title of the new ADR.
    pub title: String,
    /// ADR this one supersedes; it is marked superseded and linked back.
    pub supersedes: Option<u32>,
    /// Status, instead of the configured default status.
    pub status: Option<AdrStatus>,
    /// Tags. Need NextGen mode.
    pub tags: Vec<String>,
    /// Decision makers. Need NextGen mode.
    pub decision_makers: Vec<String>,
    /// People consulted. Need NextGen mode.
    pub consulted: Vec<String>,
    /// People informed. Need NextGen mode.
    pub informed: Vec<String>,
    /// Body sections to fill in.
    pub sections: BodySectionPatch,
    /// A link to another ADR: target, this ADR's kind, the target's kind.
    pub link: Option<(u32, LinkKind, LinkKind)>,
}

impl NewAdr {
    /// A new ADR with this title and nothing else set.
    pub fn new(title: impl Into<String>) -> Self {
        Self {
            title: title.into(),
            ..Self::default()
        }
    }

    /// Supersede ADR `number`.
    pub fn supersedes(mut self, number: u32) -> Self {
        self.supersedes = Some(number);
        self
    }

    /// Use `status` instead of the configured default.
    pub fn status(mut self, status: AdrStatus) -> Self {
        self.status = Some(status);
        self
    }

    /// Set the tags.
    pub fn tags(mut self, tags: Vec<String>) -> Self {
        self.tags = tags;
        self
    }

    /// Set the decision makers.
    pub fn decision_makers(mut self, people: Vec<String>) -> Self {
        self.decision_makers = people;
        self
    }

    /// Set the people consulted.
    pub fn consulted(mut self, people: Vec<String>) -> Self {
        self.consulted = people;
        self
    }

    /// Set the people informed.
    pub fn informed(mut self, people: Vec<String>) -> Self {
        self.informed = people;
        self
    }

    /// Fill in the context section.
    pub fn context(mut self, text: impl Into<String>) -> Self {
        self.sections.context = Some(text.into());
        self
    }

    /// Fill in the decision section.
    pub fn decision(mut self, text: impl Into<String>) -> Self {
        self.sections.decision = Some(text.into());
        self
    }

    /// Fill in the consequences section.
    pub fn consequences(mut self, text: impl Into<String>) -> Self {
        self.sections.consequences = Some(text.into());
        self
    }

    /// Fill in body sections, MADR ones included.
    pub fn sections(mut self, sections: BodySectionPatch) -> Self {
        self.sections = sections;
        self
    }

    /// Link the new ADR to `target`: `kind` on the new ADR, `reverse` on the target.
    pub fn link(mut self, target: u32, kind: LinkKind, reverse: LinkKind) -> Self {
        self.link = Some((target, kind, reverse));
        self
    }

    fn has_people(&self) -> bool {
        !(self.decision_makers.is_empty() && self.consulted.is_empty() && self.informed.is_empty())
    }
}

impl Repository {
    /// Create an ADR with everything in `new` set.
    ///
    /// Every check runs before anything is written: tags and people outside
    /// NextGen mode, invalid section text, and missing supersede or link
    /// targets are refused with no file left behind.
    ///
    /// With a custom template the ADR is rendered once with its sections and
    /// metadata filled in, so the template decides where they go. With a
    /// built-in template it is created from the template and then patched,
    /// which also fills the MADR-only sections.
    pub fn create_new(&self, new: &NewAdr) -> Result<(Adr, PathBuf)> {
        if !self.config().is_next_gen() {
            if !new.tags.is_empty() {
                return Err(Error::ConfigError(
                    "Tags require NextGen mode (YAML frontmatter)".to_string(),
                ));
            }
            if new.has_people() {
                return Err(Error::ConfigError(
                    "Decision makers, consulted and informed require NextGen mode (YAML frontmatter)"
                        .to_string(),
                ));
            }
        }
        if let Err(reason) = new.sections.validate() {
            return Err(Error::InvalidFormat {
                path: self.adr_path(),
                reason,
            });
        }
        if let Some(number) = new.supersedes {
            self.get(number)?;
        }
        if let Some((target, _, _)) = &new.link {
            self.get(*target)?;
        }

        let (mut adr, path) = if self.has_custom_template() {
            self.create_prepared(new)?
        } else {
            self.create_then_patch(new)?
        };

        if let Some((target, kind, reverse)) = &new.link {
            self.link(adr.number, *target, kind.clone(), reverse.clone())?;
            adr = self.get(adr.number)?;
        }
        Ok((adr, path))
    }

    fn apply_metadata(adr: &mut Adr, new: &NewAdr) {
        if let Some(status) = &new.status {
            adr.status = status.clone();
        }
        if !new.tags.is_empty() {
            adr.set_tags(new.tags.clone());
        }
        if !new.decision_makers.is_empty() {
            adr.set_decision_makers(new.decision_makers.clone());
        }
        if !new.consulted.is_empty() {
            adr.set_consulted(new.consulted.clone());
        }
        if !new.informed.is_empty() {
            adr.set_informed(new.informed.clone());
        }
    }

    /// Custom template: render once with everything filled in.
    fn create_prepared(&self, new: &NewAdr) -> Result<(Adr, PathBuf)> {
        let mut adr = Adr::new(self.next_number()?, &new.title);
        if let Some(status) = self.config().default_status.as_deref() {
            adr.status = status.parse().unwrap_or(AdrStatus::Proposed);
        }
        Self::apply_metadata(&mut adr, new);
        if let Some(text) = &new.sections.context {
            adr.context = text.clone();
        }
        if let Some(text) = &new.sections.decision {
            adr.decision = text.clone();
        }
        if let Some(text) = &new.sections.consequences {
            adr.consequences = text.clone();
        }
        let mut superseded = new.supersedes.map(|n| self.get(n)).transpose()?;
        if let Some(number) = new.supersedes {
            adr.add_link(AdrLink::new(number, LinkKind::Supersedes));
        }

        let path = self.create(&adr)?;
        if let Some(old) = superseded.as_mut() {
            old.status = AdrStatus::Superseded;
            old.add_link(AdrLink::new(adr.number, LinkKind::SupersededBy));
            if let Err(e) = self.update_metadata(old) {
                let _ = std::fs::remove_file(&path);
                return Err(e);
            }
        }
        adr.path = Some(path.clone());
        Ok((adr, path))
    }

    /// Built-in template: create, then write metadata and patch sections.
    fn create_then_patch(&self, new: &NewAdr) -> Result<(Adr, PathBuf)> {
        let (mut adr, mut path) = match new.supersedes {
            Some(number) => self.supersede(&new.title, number)?,
            None => self.new_adr(&new.title)?,
        };
        adr.path = Some(path.clone());

        let before = adr.clone();
        Self::apply_metadata(&mut adr, new);
        if adr != before {
            path = self.update_metadata(&adr)?;
        }
        if !new.sections.is_empty() {
            path = self.update(&adr, new.sections.clone())?;
            if let Some(text) = &new.sections.context {
                adr.context = text.clone();
            }
            if let Some(text) = &new.sections.decision {
                adr.decision = text.clone();
            }
            if let Some(text) = &new.sections.consequences {
                adr.consequences = text.clone();
            }
        }
        Ok((adr, path))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Template;
    use std::fs;
    use tempfile::TempDir;

    fn repo(ng: bool) -> (TempDir, Repository) {
        let temp = TempDir::new().unwrap();
        let repo = Repository::init(temp.path(), None, ng).unwrap();
        (temp, repo)
    }

    #[test]
    fn sets_metadata_sections_and_links() {
        let (_temp, repo) = repo(true);
        repo.new_adr("Old").unwrap();
        let (adr, path) = repo
            .create_new(
                &NewAdr::new("New")
                    .supersedes(2)
                    .status(AdrStatus::Accepted)
                    .tags(vec!["db".into()])
                    .decision_makers(vec!["Ana".into()])
                    .context("Why.")
                    .decision("What.")
                    .link(1, LinkKind::Amends, LinkKind::AmendedBy),
            )
            .unwrap();

        assert_eq!(adr.number, 3);
        let read = repo.get(3).unwrap();
        assert_eq!(read.status, AdrStatus::Accepted);
        assert_eq!(read.tags, ["db"]);
        assert_eq!(read.decision_makers, ["Ana"]);
        assert_eq!(read.context, "Why.");
        assert_eq!(read.decision, "What.");
        assert!(
            read.links
                .iter()
                .any(|l| l.target == 2 && l.kind == LinkKind::Supersedes)
        );
        assert!(
            read.links
                .iter()
                .any(|l| l.target == 1 && l.kind == LinkKind::Amends)
        );
        assert_eq!(repo.get(2).unwrap().status, AdrStatus::Superseded);
        assert!(
            repo.get(1)
                .unwrap()
                .links
                .iter()
                .any(|l| l.kind == LinkKind::AmendedBy)
        );
        assert!(path.ends_with("0003-new.md"));
    }

    #[test]
    fn refuses_before_writing_anything() {
        let (_temp, repo) = repo(false);
        let cases = [
            NewAdr::new("T").tags(vec!["x".into()]),
            NewAdr::new("T").consulted(vec!["Bo".into()]),
            NewAdr::new("T").supersedes(9),
            NewAdr::new("T").link(9, LinkKind::RelatesTo, LinkKind::RelatesTo),
        ];
        for new in cases {
            assert!(repo.create_new(&new).is_err(), "{new:?}");
            assert_eq!(repo.list().unwrap().len(), 1, "{new:?} left a file");
        }
        let err = repo
            .create_new(&NewAdr::new("T").tags(vec!["x".into()]))
            .unwrap_err();
        assert!(matches!(err, Error::ConfigError(_)), "{err}");
    }

    #[test]
    fn custom_template_renders_everything_once() {
        let (temp, repo) = repo(true);
        repo.new_adr("Old").unwrap();
        let tmpl = temp.path().join("t.md");
        fs::write(
            &tmpl,
            "# {{ number }}. {{ title }}\n\nStatus: {{ status }}\n\n## Why\n\n{{ context }}\n",
        )
        .unwrap();
        let repo = repo.with_custom_template(Template::from_file(&tmpl).unwrap());

        let (_, path) = repo
            .create_new(&NewAdr::new("New").supersedes(2).context("Because."))
            .unwrap();
        let text = fs::read_to_string(&path).unwrap();
        assert!(text.contains("## Why\n\nBecause."), "{text}");
        assert_eq!(repo.get(2).unwrap().status, AdrStatus::Superseded);
    }
}
