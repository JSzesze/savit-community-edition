//! A passive card anchored to a native text range, with no extra URL tooltip.
use crate::{State, image_store::Key, theme::ResolvedTheme};
use rune::{El, col, el, row, text};

pub(super) fn overlay(state: &State, theme: &ResolvedTheme, overlays: &mut Vec<El>) {
    let Some(hover) = state
        .unfurls
        .hover
        .as_ref()
        .filter(|h| h.shown && state.reader.selected.as_ref() == Some(&h.document))
    else {
        return;
    };
    if state.page != crate::state::Page::Library || state.is_gallery() || state.capture.open {
        return;
    }
    let Some(prepared) = state.ready_unfurl(&hover.url) else {
        return;
    };
    let value = prepared.metadata;
    let anchor = &hover.hit_rect;
    let width = 328.0_f32.min(state.shell.width - 24.0);
    let fallback = state.library.documents.iter().find(|d| {
        d.source_url
            .as_deref()
            .and_then(crate::related_links::canonical)
            .as_deref()
            == Some(hover.url.as_str())
    });
    let host = super::source::http_host(&hover.url).unwrap_or_default();
    let title = value
        .map(|p| p.title.as_str())
        .or_else(|| fallback.map(super::source::title))
        .unwrap_or(&host);
    let description = value.and_then(|p| p.description.as_deref()).or_else(|| {
        value
            .is_none()
            .then_some("Preview unavailable. Click the link to open the website.")
    });
    let wrap = width - 36.0;
    let measured = |content: &str, style: rune::TextStyle, lines: f32| {
        rune::text::measure(content, &[], style, Some(wrap))
            .1
            .min(rune::text::measure("M", &[], style, None).1 * lines)
    };
    let height = 36.0
        + 14.0
        + 8.0
        + measured(title, theme.type_.label, 2.0)
        + description.map_or(0.0, |d| 8.0 + measured(d, theme.type_.small, 3.0))
        + if prepared.image.is_some() { 120.0 } else { 0.0 };
    let x = anchor[0].clamp(12.0, (state.shell.width - width - 12.0).max(12.0));
    let below = anchor[1] + anchor[3] + 10.0;
    let y = if below + height <= state.shell.height - 12.0 {
        below
    } else {
        (anchor[1] - height - 10.0).max(theme.layout.titlebar_height + 8.0)
    };
    let mut card = super::surfaces::overlay(col(), theme)
        .key("body-link-preview")
        .instant_changes()
        .role("tooltip")
        .label("Link preview")
        .absolute(x, y)
        .w(width)
        .clip_rounded(theme.surface.radius)
        .inert();
    if let Some(image) = prepared.image {
        card = card.child(
            el().key("unfurl-image")
                .w_full()
                .h(120.0)
                .pixels_fit(image.pixels(), rune::SurfaceFit::Fill),
        );
    }
    let mut identity = row().center_y().gap(7.0).min_w(0.0);
    if let Some(image) = crate::site_icons::favicon_url(&hover.url).and_then(|url| {
        state
            .images
            .as_ref()?
            .get_snapshot(&Key::Icon(url, theme.colors.page.r < 0.2))
            .image
    }) {
        identity = identity.child(
            el().size(14.0, 14.0)
                .pixels_fit(image.pixels(), rune::SurfaceFit::Fit),
        );
    }
    identity = identity.child(
        text(value.map(|p| p.site.as_str()).unwrap_or(&host))
            .font(theme.type_.caption)
            .color(theme.colors.muted)
            .truncate()
            .grow(1.0)
            .min_w(0.0),
    );
    card = card.child(
        col()
            .w_full()
            .padding(18.0)
            .gap(8.0)
            .child(identity)
            .child(
                text(title)
                    .key("unfurl-title")
                    .w_full()
                    .font(theme.type_.label)
                    .color(theme.colors.text)
                    .wrap()
                    .max_lines(2),
            )
            .children(description.map(|description| {
                text(description)
                    .key("unfurl-description")
                    .w_full()
                    .font(theme.type_.small)
                    .color(theme.colors.muted)
                    .wrap()
                    .max_lines(3)
            })),
    );
    overlays.push(card);
}
