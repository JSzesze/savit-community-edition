//! Shared outline glyphs for the desktop UI.
use crate::{
    document_type::{DocumentKind, DocumentType, FileKind},
    library_filter::LibraryFilter,
};
use rune::{Color, El, Icon, icon};
macro_rules! outline {
    ($name:ident, $body:literal) => {
        pub(super) static $name: Icon = Icon {
            name: stringify!($name),
            view: 24.0,
            body: $body,
        };
    };
}
outline!(
    COLLECTION,
    r#"<g fill="none" stroke="currentColor" stroke-width="1.5" stroke-linejoin="round"><rect x="3" y="6" width="18" height="14" rx="2"/><path d="M7 3h10M3 10h18"/></g>"#
);
outline!(
    WORKSPACE_FOLDER,
    r#"<path d="M3 7a2 2 0 0 1 2-2h4l2 2h8a2 2 0 0 1 2 2v8a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2z" fill="none" stroke="currentColor" stroke-width="1.7" stroke-linejoin="round"/>"#
);
outline!(
    WORKSPACE_STACK,
    r#"<g fill="none" stroke="currentColor" stroke-width="1.7" stroke-linecap="round" stroke-linejoin="round"><rect x="3" y="7" width="15" height="13" rx="2"/><path d="M7 4h12a2 2 0 0 1 2 2v10"/></g>"#
);
outline!(
    WORKSPACE_BOOK,
    r#"<path d="M12 6c-3-2-6-2-9-1v13c3-1 6-1 9 1 3-2 6-2 9-1V5c-3-1-6-1-9 1v13" fill="none" stroke="currentColor" stroke-width="1.7" stroke-linejoin="round"/>"#
);
outline!(
    WORKSPACE_WORK,
    r#"<g fill="none" stroke="currentColor" stroke-width="1.7" stroke-linejoin="round"><rect x="3" y="8" width="18" height="12" rx="2"/><path d="M9 8V5h6v3M3 13h18"/></g>"#
);
outline!(
    WORKSPACE_PERSON,
    r#"<g fill="none" stroke="currentColor" stroke-width="1.7" stroke-linecap="round"><circle cx="12" cy="8" r="3.5"/><path d="M5 20v-1a7 7 0 0 1 14 0v1"/></g>"#
);
outline!(
    MORE,
    r#"<g fill="currentColor"><circle cx="5" cy="12" r="1.5"/><circle cx="12" cy="12" r="1.5"/><circle cx="19" cy="12" r="1.5"/></g>"#
);
outline!(
    TRASH,
    r#"<g fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"><path d="M4 7h16M9 7V4h6v3M6 7l1 13h10l1-13M10 10v7M14 10v7"/></g>"#
);
outline!(
    BACK,
    r#"<path d="m14 5-7 7 7 7" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"/>"#
);
outline!(
    CHEVRON_RIGHT,
    r#"<path d="m9 5 7 7-7 7" fill="none" stroke="currentColor" stroke-width="1.75" stroke-linecap="round" stroke-linejoin="round"/>"#
);
outline!(
    ADD,
    r#"<g fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round"><path d="M12 5v14M5 12h14"/></g>"#
);
outline!(
    SIDEBAR,
    r#"<g fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"><rect x="3" y="4" width="18" height="16" rx="2"/><path d="M9 4v16"/></g>"#
);
outline!(
    LIBRARY,
    r#"<g fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"><rect x="4" y="4" width="16" height="16" rx="2"/><path d="M8 4v16M12 9h4M12 13h4"/></g>"#
);
outline!(
    SETTINGS,
    r#"<g fill="none" stroke="currentColor" stroke-width="1.5" stroke-linejoin="round"><path d="M10.3 2.6h3.4l.6 2.4 1 .4 2.1-1.2 2.4 2.4-1.2 2.1.4 1 2.4.6v3.4l-2.4.6-.4 1 1.2 2.1-2.4 2.4-2.1-1.2-1 .4-.6 2.4h-3.4l-.6-2.4-1-.4-2.1 1.2-2.4-2.4 1.2-2.1-.4-1-2.4-.6v-3.4l2.4-.6.4-1-1.2-2.1 2.4-2.4 2.1 1.2 1-.4z"/><circle cx="12" cy="12" r="3"/></g>"#
);
outline!(
    EXTERNAL,
    r#"<g fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"><path d="M14 4h6v6m0-6-9 9M10 5H6a2 2 0 0 0-2 2v11a2 2 0 0 0 2 2h11a2 2 0 0 0 2-2v-4"/></g>"#
);
outline!(
    REFRESH,
    r#"<g fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"><path d="M20 11a8 8 0 1 0-2 6M20 4v7h-7"/></g>"#
);
outline!(
    ARTICLE,
    r#"<g fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"><rect x="5" y="3" width="14" height="18" rx="2"/><path d="M9 8h6m-6 4h6m-6 4h4"/></g>"#
);
outline!(
    VIDEO,
    r#"<g fill="none" stroke="currentColor" stroke-width="1.5" stroke-linejoin="round"><rect x="3" y="5" width="18" height="14" rx="3"/><path d="m10 9 5 3-5 3z"/></g>"#
);
outline!(
    AUDIO,
    r#"<g fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round"><rect x="9" y="3" width="6" height="12" rx="3"/><path d="M6 11v1a6 6 0 0 0 12 0v-1m-6 7v3m-3 0h6"/></g>"#
);
outline!(
    READING,
    r#"<g fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"><path d="m3 19 6-14 6 14M5 14h8M17 12c4-2 4 1 4 3v4m0-4c-6-2-6 6 0 3"/></g>"#
);
outline!(
    STICKY_NOTE,
    r#"<g fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"><path d="M20 14V6a2 2 0 0 0-2-2H6a2 2 0 0 0-2 2v12a2 2 0 0 0 2 2h8l6-6Z"/><path d="M14 20v-4a2 2 0 0 1 2-2h4M8 8h8m-8 4h3"/></g>"#
);
outline!(
    IMAGE,
    r#"<g fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"><rect x="3" y="4" width="18" height="16" rx="2"/><circle cx="8.5" cy="9.5" r="1.5"/><path d="m3 17 4.5-4.5 3 3 4.5-5 6 6"/></g>"#
);
outline!(
    PDF,
    r#"<g fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"><path d="M5 5a2 2 0 0 1 2-2h7l5 5v11a2 2 0 0 1-2 2H7a2 2 0 0 1-2-2zm9-2v5h5"/><rect x="8.5" y="11.5" width="7" height="6" rx="1"/></g>"#
);
outline!(
    DOCUMENT,
    r#"<g fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"><path d="M5 5a2 2 0 0 1 2-2h7l5 5v11a2 2 0 0 1-2 2H7a2 2 0 0 1-2-2zm9-2v5h5M8.5 12h7m-7 4h5"/></g>"#
);
outline!(
    SLIDES,
    r#"<g fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"><rect x="3" y="4" width="18" height="12" rx="2"/><path d="M12 16v3m-4 2 4-2 4 2M8 12v-2m4 2V8m4 4V7"/></g>"#
);
outline!(
    MARKDOWN,
    r#"<g fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"><rect x="3" y="5" width="18" height="14" rx="2"/><path d="M6.5 15V9l2.75 3.5L12 9v6m4.5-6v6m-2-2 2 2 2-2"/></g>"#
);
outline!(
    PLAIN_TEXT,
    r#"<g fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round"><path d="M4 5h16M4 10h12M4 15h16M4 20h8"/></g>"#
);
outline!(
    GLOBE,
    r#"<g fill="none" stroke="currentColor" stroke-width="1.5"><circle cx="12" cy="12" r="9"/><ellipse cx="12" cy="12" rx="4" ry="9"/><path d="M3 12h18"/></g>"#
);
outline!(
    X_MARK,
    r#"<g fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"><path d="M4 4h3.6L20 20h-3.6zM19.5 4l-5.7 6.7m-3.6 2.6L4.5 20"/></g>"#
);
outline!(
    GITHUB,
    r#"<g fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"><path d="M9 19c-2.8.7-4-1.5-5-3m5 5v-3c0-1.1.3-1.8.9-2.2C6.5 15.5 4 14.4 4 10.8c0-1.3.4-2.4 1.2-3.3-.2-.9-.1-2.1.2-3.1 1.1 0 2.6.7 3.5 1.4a12 12 0 0 1 6.2 0c.9-.7 2.4-1.4 3.5-1.4.3 1 .4 2.2.2 3.1.8.9 1.2 2 1.2 3.3 0 3.6-2.5 4.7-5.9 5 .6.4.9 1.1.9 2.2v3"/></g>"#
);

pub(super) fn library_filter(filter: LibraryFilter) -> &'static Icon {
    match filter.id {
        "notes" => &STICKY_NOTE,
        "images" => &IMAGE,
        "pdfs" => &PDF,
        "docs" => &DOCUMENT,
        "slides" => &SLIDES,
        "markdown" => &MARKDOWN,
        "text" => &PLAIN_TEXT,
        "recordings" => &AUDIO,
        "youtube" => &VIDEO,
        "x" => &X_MARK,
        "web" => &GLOBE,
        "github" => &GITHUB,
        _ => &COLLECTION,
    }
}

pub(super) fn library_filter_mark(filter: LibraryFilter, size: f32, color: Color) -> El {
    icon(library_filter(filter), size).color(color).a11y_hidden()
}

pub(super) fn source(document_type: DocumentType) -> &'static Icon {
    match document_type.kind {
        DocumentKind::X(_) => &X_MARK,
        _ if document_type.link_only => &LINK,
        DocumentKind::YouTube => &VIDEO,
        DocumentKind::Recording => &AUDIO,
        DocumentKind::GitHub => &GITHUB,
        DocumentKind::Note => &STICKY_NOTE,
        DocumentKind::File(FileKind::Image) => &IMAGE,
        DocumentKind::File(FileKind::Pdf) => &PDF,
        DocumentKind::File(FileKind::Slides) => &SLIDES,
        DocumentKind::File(FileKind::Markdown) => &MARKDOWN,
        DocumentKind::File(FileKind::Text) => &PLAIN_TEXT,
        DocumentKind::File(FileKind::Word | FileKind::Other) => &DOCUMENT,
        DocumentKind::WebArticle | DocumentKind::Other => &ARTICLE,
    }
}

outline!(
    COPY,
    r#"<g fill="none" stroke="currentColor" stroke-width="1.5" stroke-linejoin="round"><rect x="8" y="8" width="12" height="12" rx="2"/><path d="M16 8V4H4v12h4"/></g>"#
);
outline!(
    LINK,
    r#"<g fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round"><path d="m10 13 4-4m-6 6-2 2a3 3 0 0 1-4-4l5-5a3 3 0 0 1 4 0m2 5a3 3 0 0 0 4 0l5-5a3 3 0 0 0-4-4l-2 2"/></g>"#
);

outline!(
    BOOKMARK,
    r#"<path d="M6 4h12v17l-6-4-6 4z" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linejoin="round"/>"#
);
outline!(
    SAVED,
    r#"<path d="m5 12 4 4L19 6" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"/>"#
);

outline!(
    INFO,
    r#"<g fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round"><circle cx="12" cy="12" r="9"/><path d="M12 11v6M12 7h.01"/></g>"#
);
