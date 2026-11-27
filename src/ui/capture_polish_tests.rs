//! Add Link keeps real capture actions behind a compact, accessible native form.
use super::*;
use rune::{ElementInfo, Env, Key, KeyEvent, Mods, Runtime};

fn scene(dark: bool, width: f32) -> Runtime<State> {
    let mut state = State::default();
    crate::library_scene(&mut state);
    let mut rt = Runtime::new(state, view, (width, 760.0), Env::new(dark, 1.0));
    rt.on_key = Some(crate::on_key);
    rt.poll = Some(crate::poll);
    rt.frame(0.0);
    rt.update(|s, tx| s.open_capture(tx));
    rt.frame(0.0);
    rt.frame(0.0);
    rt
}
fn element(rt: &Runtime<State>, key: &str) -> ElementInfo {
    rt.elements()
        .into_iter()
        .find(|e| e.key.as_deref() == Some(key) && !e.exiting)
        .unwrap_or_else(|| panic!("missing {key}"))
}
fn click(rt: &mut Runtime<State>, key: &str) {
    let (x, y) = rt
        .find(key)
        .unwrap_or_else(|| panic!("missing interactive {key}"));
    rt.pointer_move(x, y);
    rt.pointer_down(x, y);
    rt.pointer_up(x, y);
    rt.frame(0.0);
}
fn replace(rt: &mut Runtime<State>, value: &str) {
    rt.update(|_, tx| tx.focus("capture-url", true));
    rt.frame(0.0);
    rt.key(KeyEvent {
        key: Key::Command('a'),
        mods: Mods {
            cmd: true,
            ..Default::default()
        },
    });
    rt.frame(0.0);
    rt.paste(value);
    rt.frame(0.0);
}
fn inside(inner: [f32; 4], outer: [f32; 4]) {
    assert!(
        inner[0] >= outer[0] - 0.5
            && inner[1] >= outer[1] - 0.5
            && inner[0] + inner[2] <= outer[0] + outer[2] + 0.5
            && inner[1] + inner[3] <= outer[1] + outer[3] + 0.5,
        "{inner:?} must fit {outer:?}"
    );
}
#[test]
fn add_link_opens_on_one_generous_url_field_and_an_aligned_destination() {
    for dark in [false, true] {
        for width in [420.0, 1120.0] {
            let rt = scene(dark, width);
            assert!(rt.state.capture.url.focused);
            let dialog = element(&rt, "capture-dialog");
            let input = element(&rt, "capture-url");
            let destination = element(&rt, "capture-workspace-trigger");
            assert_eq!(input.rect[3], 44.0);
            assert_eq!(destination.rect[3], 32.0);
            assert!(
                (input.rect[0] + input.rect[2] - destination.rect[0] - destination.rect[2]).abs()
                    < 0.5,
                "field right edges align"
            );
            for key in [
                "capture-url",
                "capture-workspace-trigger",
                "capture-save",
                "capture-import",
                "capture-cancel",
            ] {
                inside(element(&rt, key).rect, dialog.rect);
            }
            assert!(
                rt.elements()
                    .iter()
                    .any(|e| e.path.contains("capture-url/")
                        && e.label.as_deref() == Some("Link URL"))
            );
            assert!(
                !rt.elements().iter().any(
                    |e| e.path.contains("capture-dialog/") && e.text.as_deref() == Some("Link")
                ),
                "the title and input do not repeat a visible Link label"
            );
            assert_eq!(
                element(&rt, "capture-route").text.as_deref(),
                Some("Paste an HTTP or HTTPS link.")
            );
            assert!(
                !element(&rt, "capture-save").focusable,
                "empty links cannot be submitted"
            );
            assert!(dialog.rect[2] <= width - 32.0 + 0.5);
        }
    }
}
#[test]
fn inline_validation_keyboard_submission_busy_and_idempotent_retry_use_the_real_capture_path() {
    let mut rt = scene(false, 680.0);
    replace(&mut rt, "ftp://example.com/article");
    assert!(rt.state.capture.error.is_none());
    assert_eq!(element(&rt, "capture-validation").role, "alert");
    assert!(!element(&rt, "capture-validation").text.unwrap().is_empty());
    click(&mut rt, "capture-save");
    assert!(rt.state.capture.submission.is_none());
    assert!(!rt.state.capture.busy);
    assert!(rt.find("capture-error").is_some());
    replace(&mut rt, "https://youtu.be/abc123");
    assert!(rt.state.capture.error.is_none());
    assert_eq!(
        element(&rt, "capture-route").text.as_deref(),
        Some("Import content · YouTube transcript")
    );
    rt.key(KeyEvent {
        key: Key::Enter,
        mods: Mods::default(),
    });
    rt.frame(0.0);
    assert!(rt.state.capture.busy);
    let receipt = rt.state.capture.submission.clone().unwrap();
    assert_eq!(receipt.3, crate::capture::LinkAction::Save);
    let url = rt.state.capture.url.text.clone();
    assert!(!element(&rt, "capture-save").focusable);
    assert!(!element(&rt, "capture-workspace-trigger").focusable);
    assert!(!element(&rt, "capture-cancel").focusable);
    rt.paste("https://example.com/another");
    rt.frame(0.0);
    assert_eq!(rt.state.capture.url.text, url);
    assert!(
        rt.elements()
            .iter()
            .any(|e| e.text.as_deref() == Some("Saving…"))
    );
    rt.state
        .worker()
        .send(crate::Event::LinkSaveFailed(crate::ApiError::Network));
    rt.frame(0.0);
    assert!(!rt.state.capture.busy);
    assert!(rt.state.capture.url.focused);
    assert_eq!(element(&rt, "capture-error").role, "alert");
    assert_eq!(rt.state.capture.submission.as_ref().unwrap().2, receipt.2);
    click(&mut rt, "capture-save");
    assert!(rt.state.capture.busy);
    assert_eq!(rt.state.capture.submission.as_ref().unwrap().2, receipt.2);
}
#[test]
fn long_links_errors_and_duplicate_workspace_names_remain_inside_the_narrow_dialog() {
    for dark in [false, true] {
        let mut rt = scene(dark, 420.0);
        rt.update(|s, _| {
            s.library.workspaces[0].name =
                "Reading and research with a deliberately long workspace name".into();
            s.library.workspaces[1].name = s.library.workspaces[0].name.clone();
        });
        rt.frame(0.0);
        let url = format!("https://example.com/article?query={}", "a".repeat(3000));
        replace(&mut rt, &url);
        assert_eq!(rt.state.capture.url.text, url);
        let dialog = element(&rt, "capture-dialog").rect;
        inside(element(&rt, "capture-url").rect, dialog);
        inside(element(&rt, "capture-workspace-trigger").rect, dialog);
        click(&mut rt, "capture-workspace-trigger");
        let second = rt
            .elements()
            .into_iter()
            .find(|e| {
                e.role == "option"
                    && e.label.as_deref()
                        == Some("Reading and research with a deliberately long workspace name (2)")
            })
            .unwrap();
        click(&mut rt, second.key.as_deref().unwrap());
        assert_eq!(rt.state.capture.workspace.as_deref(), Some("research"));
        rt.update(|s,tx|s.capture_failed(crate::ApiError::Other("The website could not be reached. Your link is still here; try saving it again when the connection is available.".into()),tx));
        rt.frame(0.0);
        let dialog = element(&rt, "capture-dialog").rect;
        inside(element(&rt, "capture-error").rect, dialog);
        inside(element(&rt, "capture-actions").rect, dialog);
        assert_eq!(rt.state.capture.url.text, url);
        assert_eq!(rt.state.capture.workspace.as_deref(), Some("research"));
    }
}
#[test]
fn missing_destination_explains_the_problem_without_starting_a_submission() {
    let mut rt = scene(false, 680.0);
    rt.update(|s, _| {
        s.library.workspaces.clear();
        s.capture.workspace = None;
    });
    rt.frame(0.0);
    replace(&mut rt, "https://example.com/article");
    assert!(!element(&rt, "capture-save").focusable);
    assert!(!element(&rt, "capture-workspace-trigger").focusable);
    rt.key(KeyEvent {
        key: Key::Enter,
        mods: Mods::default(),
    });
    rt.frame(0.0);
    assert_eq!(
        element(&rt, "capture-error").text.as_deref(),
        Some("Choose a workspace for this link.")
    );
    assert!(!rt.state.capture.busy && rt.state.capture.submission.is_none());
}
