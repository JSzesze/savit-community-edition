//! Saved queries share the library's workspace, Trash and document identities.
use crate::client::Document;
use serde::{Deserialize, Serialize};

pub(crate) const SOURCE_TYPES: [(&str, &str); 5] = [
    ("text_document", "Notes"),
    ("audio_recording", "Recordings"),
    ("youtube", "YouTube"),
    ("web_article", "Articles"),
    ("github", "GitHub"),
];

pub(crate) fn normalize_tag(value: &str) -> String {
    value
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase()
}

pub(crate) fn normalize_source_domain(value: &str) -> Option<String> {
    let value = value.trim();
    let address = if value.contains("://") {
        value.to_owned()
    } else {
        format!("https://{value}")
    };
    let url = reqwest::Url::parse(&address).ok()?;
    if !matches!(url.scheme(), "http" | "https")
        || !url.username().is_empty()
        || url.password().is_some()
    {
        return None;
    }
    let host = url.host_str()?;
    let host = host.strip_suffix('.').unwrap_or(host);
    let domain = host
        .strip_prefix("www.")
        .filter(|rest| rest.contains('.'))
        .unwrap_or(host);
    (domain.len() <= 253
        && domain.contains('.')
        && domain.parse::<std::net::Ipv4Addr>().is_err()
        && domain.split('.').all(|label| {
            !label.is_empty()
                && label.len() <= 63
                && !label.starts_with('-')
                && !label.ends_with('-')
                && label
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b == b'-')
        }))
    .then(|| domain.to_owned())
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Query {
    pub types: Vec<String>,
    pub tags: Vec<String>,
    #[serde(default = "all")]
    pub tag_match: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_domain: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub assigned_document_ids: Option<Vec<String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub assigned_only: Option<bool>,
}
fn all() -> String {
    "all".into()
}
impl Query {
    pub(crate) fn assigns(&self, id: &str) -> bool {
        self.assigned_document_ids
            .as_ref()
            .is_some_and(|ids| ids.iter().any(|candidate| candidate == id))
    }

    pub fn matches(&self, document: &Document) -> bool {
        if self.assigns(&document.id) {
            return true;
        }
        if self.assigned_only == Some(true)
            && self.types.is_empty()
            && self.tags.is_empty()
            && self.source_domain.is_none()
        {
            return false;
        }
        if !self.types.is_empty() && !self.types.contains(&document.kind) {
            return false;
        }
        if let Some(domain) = &self.source_domain {
            let matches_domain = document
                .source_url
                .as_deref()
                .and_then(|source| reqwest::Url::parse(source).ok())
                .is_some_and(|url| {
                    matches!(url.scheme(), "http" | "https")
                        && url.host_str().is_some_and(|host| {
                            let host = host.trim_end_matches('.');
                            host == domain
                                || host
                                    .strip_suffix(domain)
                                    .is_some_and(|prefix| prefix.ends_with('.'))
                        })
                });
            if !matches_domain {
                return false;
            }
        }
        if self.tags.is_empty() {
            return true;
        }
        let has = |tag: &String| {
            document
                .tags
                .iter()
                .any(|candidate| normalize_tag(candidate) == normalize_tag(tag))
        };
        if self.tag_match == "any" {
            self.tags.iter().any(has)
        } else {
            self.tags.iter().all(has)
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Collection {
    pub id: String,
    pub workspace_id: String,
    pub name: String,
    pub query: Query,
    #[serde(deserialize_with = "crate::client::milliseconds")]
    pub updated_at: i64,
}

impl Collection {
    pub(crate) fn includes(&self, document: &Document) -> bool {
        document.trashed_at.is_none()
            && document.workspace_id.as_deref() == Some(self.workspace_id.as_str())
            && self.query.matches(document)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn saved_queries_combine_types_with_all_or_any_normalized_tags() {
        let document = Document {
            kind: "audio_recording".into(),
            tags: vec!["  Team   Work ".into(), "Research".into()],
            ..Default::default()
        };
        let mut query = Query {
            types: vec!["audio_recording".into(), "youtube".into()],
            tags: vec!["team work".into(), "research".into()],
            tag_match: "all".into(),
            source_domain: None,
            ..Default::default()
        };
        assert!(query.matches(&document));
        query.tags.push("missing".into());
        assert!(!query.matches(&document));
        query.tag_match = "any".into();
        assert!(query.matches(&document));
        query.types = vec!["web_article".into()];
        assert!(!query.matches(&document));
        query.types.clear();
        query.tags.clear();
        assert!(query.matches(&document));
    }

    #[test]
    fn assigned_sources_join_metadata_rules_and_assignment_only_respects_workspace() {
        let mut collection = Collection {
            workspace_id: "workspace".into(),
            query: Query {
                assigned_document_ids: Some(vec!["pinned".into()]),
                assigned_only: Some(true),
                ..Default::default()
            },
            ..Default::default()
        };
        let mut document = Document {
            id: "pinned".into(),
            workspace_id: Some("workspace".into()),
            kind: "web_article".into(),
            ..Default::default()
        };
        assert!(collection.includes(&document));
        document.workspace_id = Some("other".into());
        assert!(!collection.includes(&document));
        document.workspace_id = Some("workspace".into());
        document.id = "by-rule".into();
        assert!(!collection.includes(&document));
        collection.query.types.push("web_article".into());
        assert!(collection.includes(&document));
        document.trashed_at = Some(1);
        assert!(!collection.includes(&document));
    }

    #[test]
    fn website_rules_use_the_host_and_respect_domain_boundaries() {
        for value in [" MeDiuM.com ", "https://WWW.Medium.com:443/p/story"] {
            assert_eq!(
                normalize_source_domain(value).as_deref(),
                Some("medium.com")
            );
        }
        for value in [
            "",
            "not a site",
            "https://",
            "file://medium.com",
            "127.0.0.1",
        ] {
            assert_eq!(normalize_source_domain(value), None, "{value}");
        }
        let query = Query {
            source_domain: Some("medium.com".into()),
            ..Default::default()
        };
        for (source, expected) in [
            (Some("https://medium.com/story"), true),
            (Some("https://writer.medium.com/story"), true),
            (Some("https://medium.com./story"), true),
            (Some("https://notmedium.com/story"), false),
            (Some("https://medium.com.example.net/story"), false),
            (Some("https://example.net/?next=medium.com"), false),
            (Some("ftp://medium.com/story"), false),
            (None, false),
        ] {
            let document = Document {
                source_url: source.map(str::to_owned),
                ..Default::default()
            };
            assert_eq!(query.matches(&document), expected, "{source:?}");
        }
        let legacy: Query =
            serde_json::from_str(r#"{"types":[],"tags":[],"tagMatch":"all"}"#).unwrap();
        assert!(legacy.matches(&Document::default()));
        assert!(
            serde_json::to_value(legacy)
                .unwrap()
                .get("sourceDomain")
                .is_none()
        );
    }
}
