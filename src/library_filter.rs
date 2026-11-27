//! Built-in library filters derived from the metadata in the local catalog.
use crate::{
    client::Document,
    document_type::{DocumentKind, FileKind},
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct LibraryFilter {
    pub(crate) id: &'static str,
    pub(crate) label: &'static str,
    rule: Rule,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Rule {
    Kind(DocumentKind),
    X,
}

impl LibraryFilter {
    const fn new(id: &'static str, label: &'static str, rule: Rule) -> Self {
        Self { id, label, rule }
    }

    pub(crate) const IMAGES: Self = Self::new(
        "images",
        "Images",
        Rule::Kind(DocumentKind::File(FileKind::Image)),
    );
    pub(crate) const YOUTUBE: Self =
        Self::new("youtube", "YouTube", Rule::Kind(DocumentKind::YouTube));

    pub(crate) const ALL: [Self; 12] = [
        Self::new("notes", "Notes", Rule::Kind(DocumentKind::Note)),
        Self::IMAGES,
        Self::new(
            "pdfs",
            "PDFs",
            Rule::Kind(DocumentKind::File(FileKind::Pdf)),
        ),
        Self::new(
            "docs",
            "Docs",
            Rule::Kind(DocumentKind::File(FileKind::Word)),
        ),
        Self::new(
            "slides",
            "Slides",
            Rule::Kind(DocumentKind::File(FileKind::Slides)),
        ),
        Self::new(
            "markdown",
            "Markdown",
            Rule::Kind(DocumentKind::File(FileKind::Markdown)),
        ),
        Self::new(
            "text",
            "Text files",
            Rule::Kind(DocumentKind::File(FileKind::Text)),
        ),
        Self::new(
            "recordings",
            "Recordings",
            Rule::Kind(DocumentKind::Recording),
        ),
        Self::YOUTUBE,
        Self::new("x", "X", Rule::X),
        Self::new("web", "Web", Rule::Kind(DocumentKind::WebArticle)),
        Self::new("github", "GitHub", Rule::Kind(DocumentKind::GitHub)),
    ];

    pub(crate) fn matches(self, document: &Document) -> bool {
        self.matches_kind(document.document_type().kind)
    }

    pub(crate) fn matches_kind(self, kind: DocumentKind) -> bool {
        match self.rule {
            Rule::Kind(expected) => kind == expected,
            Rule::X => matches!(kind, DocumentKind::X(_)),
        }
    }
}
