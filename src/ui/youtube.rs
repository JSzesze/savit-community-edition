use crate::{
    State,
    client::Document,
    theme::ResolvedTheme,
    youtube::{self, Phase},
};
use rune::{El, SurfaceFit, Transition, col, el, text};
use rune_kit::{Button, ButtonVariant};

pub(super) fn build(
    state: &State,
    document: &Document,
    cover_url: Option<&str>,
    theme: &ResolvedTheme,
) -> Option<El> {
    if state.library.trash || state.reader.youtube_host.is_none() {
        return None;
    }
    youtube::video_id(document)?;
    if state.is_local_library() {
        return Some(
            Button::new("Open on YouTube")
                .variant(ButtonVariant::GhostMuted)
                .on_press_tx(crate::commands::Command::Original.metadata().3)
                .build(&theme.kit)
                .key("youtube-open-original"),
        );
    }
    let phase = state.reader.youtube.phase;
    let mut slot = el()
        .key(youtube::SLOT)
        .w_full()
        .aspect_ratio(16.0 / 9.0)
        .min_h(200.0)
        .fill(theme.colors.code_bg)
        .clip_rounded(theme.reader.hero_radius)
        .transition(Transition::none())
        .center();
    if let Some(cover) = cover_url.and_then(|url| {
        state.image_snapshot(url).image.or_else(|| {
            state
                .gallery
                .reading
                .then(|| super::gallery::thumbnail(state, document, url, theme))
                .flatten()
        })
    }) {
        slot = slot.child(
            el().key("youtube-player-poster")
                .absolute(0.0, 0.0)
                .w_full()
                .h_full()
                .pixels_fit(cover.pixels(), SurfaceFit::Fill),
        );
    }
    if phase == Phase::Failed {
        slot = slot.child(
            Button::new("Retry video")
                .variant(ButtonVariant::Contrast)
                .on_press(|s: &mut State| s.reader.youtube.reset())
                .build(&theme.kit)
                .key("youtube-player-retry"),
        );
    } else if phase == Phase::Loading {
        slot = slot.child(
            text("Loading YouTube…")
                .key("youtube-player-loading")
                .font(theme.type_.reader_meta)
                .color(theme.colors.text)
                .fill(theme.colors.reader_bg)
                .radius(theme.reader.hero_radius)
                .padding(theme.space.sm),
        );
    }
    Some(
        col()
            .w_full()
            .gap(theme.space.sm)
            .items_start()
            .child(slot)
            .children(state.can_open_original(&document.id).then(|| {
                Button::new("Open on YouTube")
                    .variant(ButtonVariant::GhostMuted)
                    .on_press_tx(crate::commands::Command::Original.metadata().3)
                    .build(&theme.kit)
                    .key("youtube-open-original")
            })),
    )
}
