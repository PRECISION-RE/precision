use super::fact_metadata_mapping::FactMetadataMapping;
use precision_claims::{CommentEntry, CommentGroup, NameSupport, PrimaryName};
use precision_contract::precision::annotation::v1 as wire;

/// Shared name and comment resolution projection.
pub(super) struct AnnotationValueMapping;

impl AnnotationValueMapping {
    pub(super) fn names(primary: &PrimaryName, aliases: &[NameSupport]) -> wire::NameResolution {
        let mut names = wire::NameResolution {
            state: wire::PrimaryNameState::PRIMARY_NAME_STATE_ABSENT.into(),
            aliases: aliases.iter().map(Self::name_support).collect(),
            ..wire::NameResolution::default()
        };
        match primary {
            PrimaryName::Absent => {}
            PrimaryName::Resolved { name } => {
                names.state = wire::PrimaryNameState::PRIMARY_NAME_STATE_RESOLVED.into();
                names.primary = Self::name_support(name).into();
            }
            PrimaryName::Unresolved { candidates } => {
                names.state = wire::PrimaryNameState::PRIMARY_NAME_STATE_UNRESOLVED.into();
                names.candidates = candidates.iter().map(Self::name_support).collect();
            }
        }
        names
    }
    pub(super) fn comments(groups: &[CommentGroup]) -> wire::CommentResolution {
        wire::CommentResolution {
            groups: groups.iter().map(Self::comment_group).collect(),
            ..wire::CommentResolution::default()
        }
    }
    fn name_support(support: &NameSupport) -> wire::NameSupport {
        wire::NameSupport {
            name: support.name().as_str().to_owned(),
            claims: support.claims().iter().map(ToString::to_string).collect(),
            ..wire::NameSupport::default()
        }
    }

    fn comment_group(group: &CommentGroup) -> wire::CommentGroup {
        wire::CommentGroup {
            source_class: FactMetadataMapping::source_class(group.source()).into(),
            entries: group.entries().iter().map(Self::comment_entry).collect(),
            ..wire::CommentGroup::default()
        }
    }

    fn comment_entry(entry: &CommentEntry) -> wire::CommentEntry {
        wire::CommentEntry {
            claim_id: entry.claim().to_string(),
            text: entry.text().as_str().to_owned(),
            evidence: FactMetadataMapping::evidence(entry.evidence()).into(),
            ..wire::CommentEntry::default()
        }
    }
}
