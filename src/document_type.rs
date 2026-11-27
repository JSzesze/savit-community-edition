//! Presentation classification from saved metadata. Renderer availability is
//! decided separately, so missing covers, transcripts, or URLs don't change the type.
use crate::{
    client::{Document, XKind},
    x_bookmark_reader,
};
use reqwest::Url;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum FileKind {
    Image,
    Pdf,
    Word,
    Slides,
    Markdown,
    Text,
    Other,
}

impl FileKind {
    fn from_metadata(value: &str) -> Self {
        match value {
            "image" => Self::Image,
            "pdf" => Self::Pdf,
            "word" => Self::Word,
            "slides" => Self::Slides,
            "markdown" => Self::Markdown,
            "text" => Self::Text,
            _ => Self::Other,
        }
    }

    fn label(self) -> &'static str {
        match self {
            Self::Image => "Image",
            Self::Pdf => "PDF",
            Self::Word => "Word document",
            Self::Slides => "Slides",
            Self::Markdown => "Markdown",
            Self::Text => "Text file",
            Self::Other => "File",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum DocumentKind {
    Note,
    File(FileKind),
    WebArticle,
    X(Option<XKind>),
    Recording,
    YouTube,
    GitHub,
    Other,
}

impl DocumentKind {
    pub(crate) fn x_kind(self) -> Option<XKind> {
        match self {
            Self::X(kind) => kind,
            _ => None,
        }
    }

    pub(crate) fn is_social(self) -> bool {
        matches!(self, Self::X(Some(XKind::Tweet | XKind::Thread)))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct DocumentType {
    pub kind: DocumentKind,
    pub link_only: bool,
}

impl DocumentType {
    pub(crate) fn resolve(document: &Document) -> Self {
        let link_only = document.is_saved_link();
        let kind = if let Some(file) = document.source_kind.as_deref() {
            DocumentKind::File(FileKind::from_metadata(file))
        } else {
            match document.kind.as_str() {
                "text_document" => DocumentKind::Note,
                "pdf" | "pdf_document" => DocumentKind::File(FileKind::Pdf),
                "youtube" => DocumentKind::YouTube,
                "audio_recording" => DocumentKind::Recording,
                "github" => DocumentKind::GitHub,
                "web_article" => web_kind(document, link_only),
                _ if link_only
                    || document.x_content.is_some()
                    || x_bookmark_reader::is_x_bookmark(&document.source_key) =>
                {
                    web_kind(document, link_only)
                }
                _ => DocumentKind::Other,
            }
        };
        Self { kind, link_only }
    }

    pub(crate) fn label(self) -> &'static str {
        match (self.kind, self.link_only) {
            (DocumentKind::X(Some(XKind::Tweet)), true) => "Tweet link",
            (_, true) => "Saved link",
            (DocumentKind::X(Some(XKind::Article)), false) => "X Article",
            (DocumentKind::X(Some(XKind::Tweet)), false) => "Tweet",
            (DocumentKind::X(Some(XKind::Thread)), false) => "Thread",
            (DocumentKind::X(None), false) => "X page",
            (DocumentKind::WebArticle, false) => "Article",
            (DocumentKind::Recording, false) => "Recording",
            (DocumentKind::YouTube, false) => "YouTube",
            (DocumentKind::GitHub, false) => "GitHub",
            (DocumentKind::Note, false) => "Note",
            (DocumentKind::File(kind), false) => kind.label(),
            (DocumentKind::Other, false) => "Document",
        }
    }

    pub(crate) fn has_transcript_view(self) -> bool {
        !self.link_only && matches!(self.kind, DocumentKind::YouTube | DocumentKind::Recording)
    }

    pub(crate) fn has_recording_view(self) -> bool {
        !self.link_only && self.kind == DocumentKind::Recording
    }

    pub(crate) fn fits_cover(self) -> bool {
        self.link_only || matches!(self.kind, DocumentKind::X(Some(_)))
    }
}

fn web_kind(document: &Document, link_only: bool) -> DocumentKind {
    if let Some(content) = document.x_content.as_ref().filter(|_| !link_only) {
        return DocumentKind::X(Some(content.kind));
    }
    if let Some(url) = x_url(document) {
        let kind = is_permalink_host(&url)
            .then(|| permalink_kind(&url, link_only))
            .flatten();
        return DocumentKind::X(kind);
    }
    if document.x_content.is_some() || x_bookmark_reader::is_x_bookmark(&document.source_key) {
        return DocumentKind::X(None);
    }
    DocumentKind::WebArticle
}

fn x_url(document: &Document) -> Option<Url> {
    let url = Url::parse(document.source_url.as_deref()?).ok()?;
    (matches!(url.scheme(), "http" | "https")
        && url.host_str().is_some_and(|host| {
            ["x.com", "twitter.com"].iter().any(|domain| {
                host == *domain
                    || host
                        .strip_suffix(domain)
                        .is_some_and(|prefix| prefix.ends_with('.'))
            })
        }))
    .then_some(url)
}

pub(crate) fn x_permalink(document: &Document) -> Option<Url> {
    x_url(document).filter(is_permalink_host)
}

fn is_permalink_host(url: &Url) -> bool {
    matches!(
        url.host_str(),
        Some(
            "x.com"
                | "www.x.com"
                | "mobile.x.com"
                | "twitter.com"
                | "www.twitter.com"
                | "mobile.twitter.com"
        )
    )
}

fn permalink_kind(url: &Url, link_only: bool) -> Option<XKind> {
    let mut path = url.path_segments()?;
    let account = path.next()?;
    let route = path.next()?;
    let valid_id = |part: Option<&str>| {
        part.is_some_and(|id| {
            !id.is_empty() && id.len() <= 19 && id.bytes().all(|byte| byte.is_ascii_digit())
        })
    };
    match (account, route) {
        (_, "article") if !link_only && valid_id(path.next()) => Some(XKind::Article),
        (_, "status") if valid_id(path.next()) => Some(XKind::Tweet),
        ("i", "web") if path.next() == Some("status") && valid_id(path.next()) => {
            Some(XKind::Tweet)
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{client::XContent, library_filter::LibraryFilter};

    #[test]
    fn captured_x_metadata_takes_precedence_and_saved_posts_stay_links() {
        let mut document = Document {
            kind: "web_article".into(),
            source_url: Some("https://mobile.twitter.com/i/web/status/123".into()),
            ..Document::default()
        };
        assert_eq!(document.document_type().label(), "Tweet");
        document.x_content = Some(XContent {
            kind: XKind::Article,
            author: None,
            handle: None,
            post_count: None,
            first_post_end: None,
            partial: false,
        });
        assert_eq!(document.document_type().label(), "X Article");
        document.source_key = "document:saved-link:one".into();
        assert_eq!(document.document_type().label(), "Tweet link");
        assert!(document.document_type().kind.is_social());
        document.source_url = Some("https://x.com/i/article/123".into());
        assert_eq!(document.document_type().label(), "Saved link");
        assert!(!document.document_type().kind.is_social());
    }

    #[test]
    fn file_metadata_and_video_source_availability_have_separate_roles() {
        let mut document = Document {
            kind: "text_document".into(),
            ..Document::default()
        };
        assert_eq!(document.document_type().kind, DocumentKind::Note);
        document.source_kind = Some("pdf".into());
        assert_eq!(document.document_type().label(), "PDF");
        let matching: Vec<_> = LibraryFilter::ALL
            .into_iter()
            .filter(|f| f.matches(&document))
            .map(|filter| filter.id)
            .collect();
        assert_eq!(matching, ["pdfs"]);

        document.kind = "youtube".into();
        document.source_kind = None;
        assert_eq!(document.document_type().kind, DocumentKind::YouTube);
        assert!(document.is_transcript());
        assert!(crate::youtube::video_id(&document).is_none());

        document.source_key = "document:saved-link:one".into();
        document.source_url = Some("https://youtu.be/M7lc1UVf-VE".into());
        assert_eq!(document.document_type().label(), "Saved link");
        assert!(!document.is_transcript());
        assert!(crate::youtube::video_id(&document).is_none());
    }
}
