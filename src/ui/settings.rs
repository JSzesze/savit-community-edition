use crate::{State, processing_keys::ProcessingKey, theme::ResolvedTheme};
use rune::{El, ScrollSpec, col, row, text};
use rune_kit::{Button, ButtonVariant, Switch, TextInput};

pub(super) fn build(state: &State, theme: &ResolvedTheme) -> El {
    let mut content = col()
        .w_full()
        .max_w(theme.layout.settings_width)
        .gap(theme.space.settings_pad)
        .child(
            col()
                .gap(theme.space.sm)
                .child(
                    text("Settings")
                        .font(theme.type_.page_title)
                        .color(theme.colors.text),
                )
                .child(
                    text("Personalize Savit and manage this Mac.")
                        .font(theme.type_.body)
                        .color(theme.colors.muted),
                ),
        );
    if let Some(error) = &state.error {
        content = content.child(
            text(error)
                .key("settings-error")
                .font(theme.type_.error)
                .color(theme.colors.danger)
                .wrap(),
        );
    }
    content = content
        .child(section(
            "appearance-section",
            "Appearance",
            super::appearance::build(state, theme),
            theme,
        ))
        .child(section(
            "reading-section",
            "Reading",
            super::reading_controls::build(state, theme),
            theme,
        ));
    if state.is_local_library() {
        content = content
            .child(section("processing-section", "Link imports", processing_key(
                state,
                ProcessingKey::Supadata,
                "Article and public X links go to Repruv. YouTube links go to Supadata using your API key. Both save the result on this Mac.",
                theme,
            ), theme))
            .child(section("pdf-import-section", "PDF imports", processing_key(
                state,
                ProcessingKey::Mistral,
                "Savit reads PDFs on this Mac by default. Enable Mistral OCR to send PDFs you import directly to Mistral using your key. The original and extracted text are saved on this Mac.",
                theme,
            ), theme))
            .child(section("meeting-processing-section", "Meeting processing",
                col().gap(theme.space.md)
                    .child(live_meeting_settings(state, theme))
                    .children(crate::fluid_speech::supported().then(|| fluid_speech(state, theme)))
                    .child(processing_key(state, ProcessingKey::Soniox,
                        "Choose Soniox on a recording to send its audio directly to Soniox using your key.", theme))
                    .child(processing_key(state, ProcessingKey::MistralInsights,
                        "Choose Mistral on a recording to send transcript excerpts directly to Mistral for insights.", theme)),
                theme));
        if crate::semantic_search::model_supported() {
            content = content.child(section("local-search-section", "Search", semantic_search(state, theme), theme));
        }
    }
    if crate::playground::available() {
        content = content.child(section(
            "components-section",
            "Components",
            col()
                .gap(theme.space.md)
                .child(
                    text("Explore the component inventory, compare states, and replay interactions with sample content.")
                        .font(theme.type_.body)
                        .color(theme.colors.muted)
                        .wrap(),
                )
                .child(
                    row().child(
                        Button::new("Open Playground")
                            .variant(ButtonVariant::Neutral)
                            .on_press_tx(|_: &mut State, tx| tx.open_playground())
                            .build(&theme.kit)
                            .key("settings-playground"),
                    ),
                ),
            theme,
        ));
    }
    col()
        .key("settings-page")
        .role("group")
        .label("Settings")
        .grow(1.0)
        .min_h(0.0)
        .w_full()
        .scroll(ScrollSpec {
            stick_bottom: false,
        })
        .child(
            row()
                .w_full()
                .justify_center()
                .px(theme.space.reader_x)
                .pt(theme.space.reader_top)
                .pb(theme.space.reader_bottom)
                .child(content),
        )
}

fn live_meeting_settings(state: &State, theme: &ResolvedTheme) -> El {
    use crate::meeting_processing::{Engine, live::Speech};
    let providers = state.appearance.live_providers;
    let enabled = !state.appearance.live_insights_off;
    let local_supported = crate::fluid_speech::macos_major().is_some_and(|major| major >= 26);
    let detail = |copy: &'static str| {
        text(copy).font(theme.type_.body).color(theme.colors.muted).wrap()
    };
    let kit = super::popover_form::kit(theme);
    col().gap(theme.space.md)
        .child(Switch::new(enabled)
            .label("Live insights")
            .on_toggle_tx(|s: &mut State, tx| {
                s.appearance.set_live_insights(s.appearance.live_insights_off);
                tx.instant();
            })
            .build(&theme.kit)
            .key("settings-live-meeting-insights"))
        .child(detail(if enabled {
            "Provider choices apply to new recordings."
        } else {
            "Choose a transcription engine after you stop recording."
        }))
        .children(enabled.then(|| col().gap(theme.space.md)
            .child(super::popover_form::field("Live transcription",
                super::segmented_picker::build(
                    "settings-live-speech-provider", "Live transcription provider",
                    &["Apple Speech", "Soniox"],
                    Some(usize::from(providers.speech == Speech::Soniox)), theme,
                    |s: &mut State, index, tx| {
                        let mut providers = s.appearance.live_providers;
                        providers.speech = [Speech::Apple, Speech::Soniox][index.min(1)];
                        s.appearance.set_live_providers(providers);
                        tx.instant();
                    }), &kit))
            .child(super::popover_form::field("Live insight cards",
                super::segmented_picker::build(
                    "settings-live-insight-provider", "Live insight provider",
                    &["Apple Intelligence", "Mistral"],
                    Some(usize::from(providers.insights == Engine::Byok)), theme,
                    |s: &mut State, index, tx| {
                        let mut providers = s.appearance.live_providers;
                        providers.insights = [Engine::OnDevice, Engine::Byok][index.min(1)];
                        s.appearance.set_live_providers(providers);
                        tx.instant();
                    }), &kit))
            .child(detail("Soniox receives live audio. Mistral receives transcript excerpts. Each uses your saved API key."))
            .children((!local_supported).then(|| detail("Apple Speech and Apple Intelligence require macOS 26 or later.")))))
}

fn fluid_speech(state: &State, theme: &ResolvedTheme) -> El {
    let model = &state.meeting_processing.fluid;
    let installed = crate::fluid_speech::installed();
    let detail = if model.busy && model.downloading {
        format!("Downloading Fluid Speech Pro · {}%",
            (model.downloaded * 100 / crate::fluid_speech::DOWNLOAD_BYTES).min(100))
    } else if model.busy {
        "Removing Fluid Speech Pro…".into()
    } else if let Some(error) = &model.error {
        error.clone()
    } else if installed {
        "Fluid Speech Pro is ready. Select it on a saved recording.".into()
    } else if crate::fluid_speech::macos_major().is_some_and(|major| major >= 26) {
        "Apple Speech is built in. Download Fluid Speech Pro (622 MiB) for another on-device transcription option.".into()
    } else {
        "Download Fluid Speech Pro (622 MiB) to transcribe recordings on this Mac.".into()
    };
    col().gap(theme.space.sm)
        .child(text(detail)
            .role(if model.error.is_some() { "alert" } else { "status" })
            .font(theme.type_.body)
            .color(if model.error.is_some() { theme.colors.danger } else { theme.colors.muted }).wrap())
        .children((!model.busy).then(|| row().child(
            Button::new(if installed { "Remove Fluid Speech Pro" } else { "Download Fluid Speech Pro" })
                .variant(ButtonVariant::Outline)
                .disabled(installed && state.meeting_processing.job.is_some())
                .on_press_tx(move |s: &mut State, tx| s.change_fluid_speech(!installed, tx))
                .build(&theme.kit)
                .key("settings-fluid-speech")
        )))
}

fn semantic_search(state: &State, theme: &ResolvedTheme) -> El {
    let ready = crate::semantic_search::model_ready();
    let pending = state.semantic_index.model_downloading;
    let error = state.semantic_index.model_error;
    let detail = if pending {
        "Downloading the search model…"
    } else if error {
        "Couldn’t download the search model. Check your connection and try again."
    } else if ready {
        "Search by meaning on this Mac."
    } else {
        "Download the 485 MB model once to search by meaning offline."
    };
    col().gap(theme.space.sm)
        .child(text(detail).role(if error { "alert" } else { "status" })
            .font(theme.type_.body).color(if error { theme.colors.danger } else { theme.colors.muted }).wrap())
        .children((!ready && !pending).then(|| {
            row().child(Button::new(if error { "Retry download" } else { "Download search model" })
                .variant(ButtonVariant::Outline)
                .on_press_tx(State::download_semantic_model)
                .build(&theme.kit)
                .key("local-search-download"))
        }))
}

fn section(key: &str, title: &str, body: El, theme: &ResolvedTheme) -> El {
    super::surfaces::panel(
        col()
            .key(key)
            .role("group")
            .label(title)
            .w_full()
            .padding(theme.space.settings_pad)
            .gap(theme.space.panel_gap)
            .child(
                text(title)
                    .font(theme.type_.section)
                    .color(theme.colors.text),
            )
            .child(body),
        theme,
    )
}

fn processing_key(state: &State, provider: ProcessingKey, detail: &str, theme: &ResolvedTheme) -> El {
    let key = state.processing_key(provider);
    let name = provider.name();
    let (input_key, save_key, remove_key, save_label) = match provider {
        ProcessingKey::Supadata => ("supadata-key", "supadata-save", "supadata-remove", "Save key"),
        ProcessingKey::Mistral => ("mistral-key", "mistral-save", "mistral-remove", "Enable Mistral OCR"),
        ProcessingKey::Soniox => ("soniox-key", "soniox-save", "soniox-remove", "Save key"),
        ProcessingKey::MistralInsights => ("mistral-meeting-key", "mistral-meeting-save", "mistral-meeting-remove", "Save key"),
    };
    let placeholder = if key.present == Some(true) {
        "Enter a replacement key".into()
    } else {
        format!("Enter your {name} API key")
    };
    let saved = format!("{name} key saved in Keychain");
    col()
        .gap(theme.space.md)
        .child(text(detail)
            .font(theme.type_.body).color(theme.colors.muted).wrap())
        .child(
            TextInput::new(&key.draft)
                .label(format!("{name} API key"))
                .placeholder(placeholder)
                .secure()
                .width(None)
                .disabled(key.busy)
                .on_edit(move |s: &mut State| &mut s.processing_key_mut(provider).draft)
                .on_change(move |s: &mut State, _| s.processing_key_mut(provider).error = None)
                .on_submit(move |s: &mut State, tx| s.save_processing_key(provider, tx))
                .build(&theme.kit)
                .key(input_key),
        )
        .child(
            row().gap(theme.space.sm).center_y()
                .child(Button::new(save_label).disabled(key.busy || key.draft.text.trim().is_empty())
                    .on_press_tx(move |s: &mut State, tx| s.save_processing_key(provider, tx)).build(&theme.kit).key(save_key))
                .children((key.present == Some(true)).then(|| {
                    Button::new("Remove key").variant(ButtonVariant::Ghost).disabled(key.busy)
                        .on_press_tx(move |s: &mut State, tx| s.remove_processing_key(provider, tx)).build(&theme.kit).key(remove_key)
                })),
        )
        .child(text(key.error.as_deref().unwrap_or(if key.busy {
            "Updating Keychain…"
        } else if key.present == Some(true) {
            &saved
        } else {
            "Keys are stored in macOS Keychain."
        }))
        .role(if key.error.is_some() { "alert" } else { "status" })
        .font(theme.type_.small)
        .color(if key.error.is_some() { theme.colors.danger } else { theme.colors.muted })
        .wrap())
}
