//! A persistent, non-activating capture capsule. It never owns or stops capture on hide.
use crate::{
    meeting_view::{self, MeetingPhase, MeetingView},
    theme::{ResolvedTheme, ThemeSettings},
};
use rune::{
    Align, App, Cx, El, KeyPolicy, OverlayHandle, OverlayInput, OverlayLevel, OverlayOptions,
    OverlaySpec, ScreenEdge, Waker, col, el, row, text,
};
use rune_kit::{Button, ButtonVariant, ControlSize};
use std::sync::mpsc::{self, Receiver, Sender};

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct OverlaySource {
    pub label: String,
    pub available: bool,
    pub level: f32,
}
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct OverlaySnapshot {
    pub document_id: Option<String>,
    pub title: String,
    pub phase: MeetingPhase,
    pub elapsed: f64,
    pub microphone: OverlaySource,
    pub system_audio: OverlaySource,
    pub error: Option<String>,
    pub transcription_error: Option<String>,
    pub theme: ThemeSettings,
}
impl OverlaySnapshot {
    pub fn from_view(view: &MeetingView, theme: ThemeSettings) -> Self {
        let source = |value: &crate::meeting_view::SourceHealth| OverlaySource {
            label: value.label.clone(),
            available: value.available,
            level: value.level,
        };
        Self {
            document_id: view.document_id.clone(),
            title: view.display_title().to_owned(),
            phase: view.phase,
            elapsed: view.elapsed,
            microphone: source(&view.microphone),
            system_audio: source(&view.system_audio),
            error: view.error.clone(),
            transcription_error: view.transcription_error.clone(),
            theme,
        }
    }
    fn visible(&self) -> bool {
        !matches!(self.phase, MeetingPhase::Idle | MeetingPhase::Ready) || self.error.is_some()
    }
}
impl Default for OverlaySnapshot {
    fn default() -> Self {
        Self::from_view(&MeetingView::default(), ThemeSettings::default())
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum OverlayAction {
    Stop,
    Open,
    RetryTranscript,
    Dismiss,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct OverlayRequest {
    pub action: OverlayAction,
    pub document_id: Option<String>,
}

impl OverlayRequest {
    fn belongs_to(&self, document_id: Option<&str>) -> bool {
        self.document_id.as_deref() == document_id
    }
}

struct OverlayState {
    snapshot: OverlaySnapshot,
    actions: Sender<OverlayRequest>,
    wake: Waker,
    dispatch_error: Option<String>,
}
impl OverlayState {
    fn send(&mut self, action: OverlayAction) {
        // The control channel is unbounded: Stop cannot disappear because a queue is full.
        match self.actions.send(OverlayRequest {
            action,
            document_id: self.snapshot.document_id.clone(),
        }) {
            Ok(()) => {
                self.dispatch_error = None;
                (self.wake)();
            }
            Err(_) => {
                self.dispatch_error =
                    Some("Recorder connection unavailable. Open Savit to stop recording.".into())
            }
        }
    }
}

pub(crate) struct MeetingOverlay {
    handle: OverlayHandle<OverlayState>,
    actions: Receiver<OverlayRequest>,
    snapshot: Option<OverlaySnapshot>,
    shown: bool,
    dismissed: bool,
}
impl MeetingOverlay {
    /// Install once before the app event loop starts; later updates reuse this window.
    pub fn new<S: 'static>(app: &mut App<S>, wake: Waker) -> Self {
        let (sender, actions) = mpsc::channel();
        let handle = app.overlay(
            OverlaySpec {
                name: "Savit recording",
                // Transparent space below the drawn .hit() surface permits two
                // warning lines without resizing the native window on meter ticks.
                size: (368.0, 200.0),
                edge: ScreenEdge::Top,
                margin: 42.0,
                align: Align::End,
                inset: 16.0,
                interactive: true,
                view,
            }
            .options(OverlayOptions {
                input: OverlayInput::Regions,
                keys: KeyPolicy::None,
                level: OverlayLevel::Status,
                ..Default::default()
            }),
            OverlayState {
                snapshot: OverlaySnapshot::default(),
                actions: sender,
                wake,
                dispatch_error: None,
            },
        );
        Self {
            handle,
            actions,
            snapshot: None,
            shown: false,
            dismissed: false,
        }
    }
    pub fn update(&mut self, snapshot: OverlaySnapshot) {
        let new_capture = self.snapshot.as_ref().is_none_or(|previous| {
            previous.document_id != snapshot.document_id
                || (!previous.phase.capturing() && snapshot.phase.capturing())
        });
        if new_capture {
            self.dismissed = false;
        }
        if self.snapshot.as_ref() == Some(&snapshot) {
            return;
        }
        let show = snapshot.visible() && !self.dismissed;
        self.snapshot = Some(snapshot.clone());
        self.handle.update(move |state, tx| {
            state.snapshot = snapshot;
            state.dispatch_error = None;
            tx.instant();
        });
        if show && !self.shown {
            self.handle.show();
            self.shown = true;
        }
        if !show {
            self.hide();
        }
    }
    /// Read on the main app poll; actions wake that app even when its window is hidden.
    pub fn drain(&mut self) -> Vec<OverlayRequest> {
        self.actions.try_iter().collect()
    }
    fn dismiss(&mut self) {
        self.dismissed = true;
        self.hide();
    }
    pub fn hide(&mut self) {
        if self.shown {
            self.handle.hide();
            self.shown = false;
        }
    }
    pub fn failure(&self) -> Option<String> {
        self.handle.failure()
    }
}

impl crate::State {
    /// An overlay action belongs to the exact displayed recording. The parent
    /// also drains before resetting startup, where the document ID is still None.
    pub(crate) fn poll_meeting_overlay(&mut self) -> bool {
        let requests = self
            .meeting_overlay
            .as_mut()
            .map(MeetingOverlay::drain)
            .unwrap_or_default();
        let mut changed = false;
        for request in requests {
            if !request.belongs_to(self.meeting.document_id.as_deref()) {
                continue;
            }
            match request.action {
                OverlayAction::Stop if self.meeting.phase.can_stop() => {
                    self.meeting_stop();
                    changed = true;
                }
                OverlayAction::Open => {
                    self.meeting_open();
                    if let Some(app) = &self.app {
                        app.open();
                    }
                    changed = true;
                }
                OverlayAction::RetryTranscript
                    if self.meeting.phase == MeetingPhase::Recording
                        && self.meeting.transcription_error.is_some() =>
                {
                    self.meeting_retry_transcript();
                    changed = true;
                }
                OverlayAction::Dismiss if !self.meeting.phase.capturing() => {
                    if let Some(overlay) = &mut self.meeting_overlay {
                        overlay.dismiss();
                    }
                    changed = true;
                }
                _ => {}
            }
        }
        let snapshot = OverlaySnapshot::from_view(&self.meeting, self.appearance.settings);
        if let Some(overlay) = &mut self.meeting_overlay {
            overlay.update(snapshot);
            let warning = if self.meeting.phase.capturing() {
                overlay.failure().map(|_| {
                    "Floating recording controls are unavailable. Use Stop in Savit.".to_owned()
                })
            } else {
                None
            };
            if self.meeting.overlay_error != warning {
                self.meeting.overlay_error = warning;
                changed = true;
            }
        }
        changed
    }
}

fn view(state: &OverlayState, cx: &mut Cx<OverlayState>) -> El {
    let snapshot = &state.snapshot;
    let theme = ResolvedTheme::get(snapshot.theme, cx.system_dark());
    cx.foreground(theme.colors.text);
    let mut header = row()
        .w_full()
        .min_w(0.0)
        .gap(8.0)
        .center_y()
        .child(
            col()
                .grow(1.0)
                .min_w(0.0)
                .gap(3.0)
                .child(
                    text(&snapshot.title)
                        .font(theme.type_.caption_medium)
                        .color(theme.colors.text)
                        .truncate(),
                )
                .child(
                    text(snapshot.phase.label())
                        .font(theme.type_.caption)
                        .color(theme.colors.muted)
                        .truncate(),
                ),
        )
        .child(
            text(meeting_view::clock(snapshot.elapsed))
                .font(theme.type_.caption_medium)
                .color(theme.colors.text),
        );
    if snapshot.phase.can_stop() {
        header = header.child(
            Button::new("Stop")
                .variant(ButtonVariant::Danger)
                .control_size(ControlSize::Small)
                .on_press(|s: &mut OverlayState| s.send(OverlayAction::Stop))
                .build(&theme.kit)
                .key("meeting-overlay-stop")
                .label("Stop recording"),
        );
    }
    let mut body = col()
        .key("meeting-overlay")
        .role("group")
        .label("Savit recording controls")
        .w_full()
        .min_w(0.0)
        .padding(12.0)
        .gap(7.0)
        .radius(12.0)
        .fill(theme.colors.surface)
        .border(0.5, theme.colors.border)
        .hit()
        .child(header);
    if matches!(
        snapshot.phase,
        MeetingPhase::Preparing | MeetingPhase::Recording
    ) {
        body = body
            .child(
                source_row(
                    "Microphone",
                    &snapshot.microphone,
                    snapshot.phase == MeetingPhase::Recording,
                    theme,
                )
                .key("meeting-overlay-microphone"),
            )
            .child(
                source_row(
                    "Mac audio",
                    &snapshot.system_audio,
                    snapshot.phase == MeetingPhase::Recording,
                    theme,
                )
                .key("meeting-overlay-system-audio"),
            );
    } else if matches!(
        snapshot.phase,
        MeetingPhase::Uploading | MeetingPhase::Transcribing
    ) {
        body = body.child(
            text("Audio saved on this Mac")
                .font(theme.type_.caption)
                .color(theme.colors.muted),
        );
    }
    if let Some(error) = state.dispatch_error.as_ref().or(snapshot.error.as_ref()) {
        body = body.child(
            text(error)
                .key("meeting-overlay-error")
                .role("alert")
                .font(theme.type_.caption)
                .color(theme.colors.danger)
                .max_lines(2),
        );
    }
    if snapshot.phase == MeetingPhase::Recording
        && let Some(error) = &snapshot.transcription_error
    {
        body = body.child(
            text("Live transcript unavailable · audio still recording")
                .key("meeting-overlay-transcript-notice")
                .role("status")
                .font(theme.type_.caption)
                .color(theme.colors.danger)
                .max_lines(2)
                .help(error),
        );
    }
    let mut actions = row().w_full().min_w(0.0).gap(8.0).center_y().child(
        Button::new("Open recording")
            .variant(ButtonVariant::Ghost)
            .control_size(ControlSize::Small)
            .on_press(|s: &mut OverlayState| s.send(OverlayAction::Open))
            .build(&theme.kit)
            .key("meeting-overlay-open"),
    );
    if snapshot.phase == MeetingPhase::Recording && snapshot.transcription_error.is_some() {
        actions = actions.child(
            Button::new("Retry transcript")
                .variant(ButtonVariant::Ghost)
                .control_size(ControlSize::Small)
                .on_press(|s: &mut OverlayState| s.send(OverlayAction::RetryTranscript))
                .build(&theme.kit)
                .key("meeting-overlay-transcript-retry"),
        );
    }
    if !snapshot.phase.capturing() {
        actions = actions.child(
            Button::new("Dismiss")
                .variant(ButtonVariant::Ghost)
                .control_size(ControlSize::Small)
                .on_press(|s: &mut OverlayState| s.send(OverlayAction::Dismiss))
                .build(&theme.kit)
                .key("meeting-overlay-dismiss"),
        );
    }
    col().w_full().padding(4.0).child(body.child(actions))
}

fn source_row(name: &str, source: &OverlaySource, recording: bool, theme: &ResolvedTheme) -> El {
    let warning = recording && !source.available;
    let label = meeting_view::source_label(name, &source.label);
    let mut bars = row().w(20.0).h(14.0).gap(2.0).center_y().a11y_hidden();
    let level = if source.level.is_finite() {
        source.level.clamp(0.0, 1.0)
    } else {
        0.0
    };
    for shape in [0.45, 0.75, 1.0, 0.75, 0.45] {
        bars = bars.child(el().w(2.0).h(3.0 + 11.0 * level * shape).radius(1.0).fill(
            if source.available {
                theme.colors.accent
            } else {
                theme.colors.muted.alpha(0.25)
            },
        ));
    }
    row()
        .w_full()
        .min_w(0.0)
        .gap(8.0)
        .center_y()
        .child(bars)
        .role(if warning { "status" } else { "group" })
        .label(&label)
        .child(
            text(&label)
                .font(theme.type_.caption)
                .color(if warning {
                    theme.colors.danger
                } else {
                    theme.colors.muted
                })
                .truncate()
                .help(&label),
        )
}

#[cfg(test)]
mod tests {
    use super::*;
    use rune::{Env, Runtime};
    use std::sync::Arc;
    fn recording() -> OverlaySnapshot {
        OverlaySnapshot {
            phase: MeetingPhase::Recording,
            elapsed: 93.0,
            title: "Design sync".into(),
            microphone: OverlaySource {
                label: "Capturing".into(),
                available: true,
                level: 0.3,
            },
            system_audio: OverlaySource {
                label: "Unavailable · microphone only".into(),
                available: false,
                level: 0.0,
            },
            ..Default::default()
        }
    }
    #[test]
    fn overlay_stop_is_visible_without_hover_and_dispatches_to_the_owner() {
        let (sender, receiver) = mpsc::channel();
        let mut runtime = Runtime::new(
            OverlayState {
                snapshot: recording(),
                actions: sender,
                wake: Arc::new(|| {}),
                dispatch_error: None,
            },
            view,
            (368.0, 156.0),
            Env::new(true, 1.0),
        );
        runtime.frame(0.0);
        let (x, y) = runtime.find("meeting-overlay-stop").unwrap();
        runtime.pointer_down(x, y);
        runtime.pointer_up(x, y);
        runtime.frame(0.0);
        assert_eq!(
            receiver.try_recv(),
            Ok(OverlayRequest {
                action: OverlayAction::Stop,
                document_id: None
            })
        );
        assert!(runtime.find("meeting-overlay-system-audio").is_some());
        assert!(runtime.find("meeting-overlay-dismiss").is_none());
    }
    #[test]
    fn dispatch_failure_is_shown_and_processing_does_not_lose_the_capsule() {
        let (sender, receiver) = mpsc::channel();
        drop(receiver);
        let mut state = OverlayState {
            snapshot: recording(),
            actions: sender,
            wake: Arc::new(|| {}),
            dispatch_error: None,
        };
        state.send(OverlayAction::Stop);
        assert!(state.dispatch_error.is_some());
        state.snapshot.phase = MeetingPhase::Transcribing;
        assert!(state.snapshot.visible());
        state.snapshot.phase = MeetingPhase::Ready;
        assert!(!state.snapshot.visible());
    }

    #[test]
    fn queued_controls_cannot_target_a_different_recording() {
        let request = OverlayRequest {
            action: OverlayAction::Stop,
            document_id: Some("older-recording".into()),
        };
        assert!(request.belongs_to(Some("older-recording")));
        assert!(!request.belongs_to(Some("newer-recording")));
        assert!(!request.belongs_to(None));
    }

    #[test]
    fn transcript_failure_retains_stop_and_retries_only_the_displayed_transcript() {
        let (sender, receiver) = mpsc::channel();
        let mut snapshot = recording();
        snapshot.document_id = Some("this-recording".into());
        snapshot.transcription_error = Some("Provider disconnected".into());
        let mut runtime = Runtime::new(
            OverlayState {
                snapshot,
                actions: sender,
                wake: Arc::new(|| {}),
                dispatch_error: None,
            },
            view,
            (368.0, 200.0),
            Env::new(false, 1.0),
        );
        runtime.frame(0.0);
        assert!(runtime.find("meeting-overlay-stop").is_some());
        assert!(runtime.find("meeting-overlay-transcript-notice").is_some());
        let (x, y) = runtime.find("meeting-overlay-transcript-retry").unwrap();
        runtime.pointer_down(x, y);
        runtime.pointer_up(x, y);
        runtime.frame(0.0);
        assert_eq!(
            receiver.try_recv(),
            Ok(OverlayRequest {
                action: OverlayAction::RetryTranscript,
                document_id: Some("this-recording".into()),
            })
        );
    }
}
