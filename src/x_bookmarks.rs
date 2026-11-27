//! Import previews are scoped to the open picker. Only saved document metadata enters the library.
use crate::{ApiError, Cache, Document, Event, Session, State, Tx, client};
use serde::Deserialize;
use std::{
    collections::HashSet,
    time::{Duration, Instant},
};

pub(crate) const MAX_SELECTION: usize = 25;
const POLL_INTERVAL: Duration = Duration::from_secs(2);
const AUTHORIZATION_TTL: Duration = Duration::from_secs(10 * 60);
const PICKER_PREVIEW_TTL: Duration = Duration::from_secs(10 * 60);

#[derive(Deserialize)]
struct LaunchImport {
    imported: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Operation {
    Status,
    Connect,
    Disconnect,
    Inbox,
    Page,
    Save,
}

#[derive(Default)]
pub(crate) struct Picker {
    pub open: bool,
    pub workspace: Option<String>,
    pub workspace_open: bool,
    pub available: Option<bool>,
    pub connection: Option<Account>,
    pub pending: bool,
    pub working: Option<Operation>,
    pub bookmarks: Vec<Bookmark>,
    pub selected: HashSet<String>,
    pub fetched: bool,
    pub showing_inbox: bool,
    pub next_cursor: Option<String>,
    pub error: Option<String>,
    pub notice: Option<String>,
    generation: u64,
    poll_at: Option<Instant>,
    deadline: Option<Instant>,
    preview_expires_at: Option<Instant>,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Account {
    pub username: String,
    pub user_id: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Status {
    available: bool,
    connection: Option<Account>,
    pending: bool,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Bookmark {
    pub post_id: String,
    pub url: String,
    pub text: Option<String>,
    pub author: Option<String>,
    pub saved: bool,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Page {
    bookmarks: Vec<Bookmark>,
    next_cursor: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct AccountResponse<T> {
    user_id: String,
    #[serde(flatten)]
    value: T,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Authorization {
    authorization_url: String,
}

#[derive(Deserialize)]
struct Saved {
    documents: Vec<Document>,
}

enum Request {
    Status,
    Connect,
    Disconnect,
    Inbox,
    Page(Option<String>),
    Save {
        workspace: String,
        post_ids: Vec<String>,
    },
}

pub(crate) enum Response {
    Status(Status),
    Connect(String),
    Disconnect,
    Inbox(Page),
    Page(Option<String>, Page),
    Save(Vec<String>, Vec<Document>),
}

impl Picker {
    pub(crate) fn reset(&mut self) {
        *self = Self {
            generation: self.generation.wrapping_add(1),
            ..Self::default()
        };
    }

    fn clear_bookmarks(&mut self) {
        self.bookmarks.clear();
        self.selected.clear();
        self.next_cursor = None;
        self.fetched = false;
        self.showing_inbox = false;
        self.notice = None;
        self.preview_expires_at = None;
    }

    fn apply_page(&mut self, cursor: Option<String>, page: Page) {
        if cursor.is_none() {
            self.clear_bookmarks();
        }
        let mut seen = HashSet::with_capacity(self.bookmarks.len() + page.bookmarks.len());
        seen.extend(
            self.bookmarks
                .iter()
                .map(|bookmark| bookmark.post_id.clone()),
        );
        self.bookmarks.extend(
            page.bookmarks
                .into_iter()
                .filter(|bookmark| seen.insert(bookmark.post_id.clone())),
        );
        self.next_cursor = page
            .next_cursor
            .filter(|next| Some(next) != cursor.as_ref());
        self.fetched = true;
        if self
            .bookmarks
            .iter()
            .any(|bookmark| bookmark.text.is_some())
        {
            self.preview_expires_at
                .get_or_insert(Instant::now() + PICKER_PREVIEW_TTL);
        }
    }

    fn toggle(&mut self, post_id: &str) {
        if self.working == Some(Operation::Save) {
            return;
        }
        if self.selected.remove(post_id) {
            return;
        }
        if self.selected.len() < MAX_SELECTION
            && self
                .bookmarks
                .iter()
                .any(|bookmark| bookmark.post_id == post_id && !bookmark.saved)
        {
            self.selected.insert(post_id.to_owned());
            self.notice = None;
        }
    }

    fn apply_status(&mut self, status: Status, now: Instant) {
        let was_pending = self.pending;
        if self.connection.as_ref().map(|account| &account.user_id)
            != status.connection.as_ref().map(|account| &account.user_id)
            || !status.available
        {
            self.clear_bookmarks();
        }
        self.available = Some(status.available);
        self.connection = status.connection;
        self.pending = status.available && status.pending;
        if self.pending {
            let deadline = self.deadline.get_or_insert(now + AUTHORIZATION_TTL);
            self.poll_at = Some((now + POLL_INTERVAL).min(*deadline));
        } else {
            self.poll_at = None;
            self.deadline = None;
            if was_pending && self.connection.is_none() {
                self.notice = Some("X wasn’t connected. You can try again.".into());
            }
        }
    }
}

impl Request {
    fn operation(&self) -> Operation {
        match self {
            Self::Status => Operation::Status,
            Self::Connect => Operation::Connect,
            Self::Disconnect => Operation::Disconnect,
            Self::Inbox => Operation::Inbox,
            Self::Page(_) => Operation::Page,
            Self::Save { .. } => Operation::Save,
        }
    }

    fn send(self, session: &Session) -> Result<Response, ApiError> {
        client::validate_session(session)?;
        let http = client::cloud_client()?;
        let base = format!("{}/api/v1/desktop/x", session.api_base_url);
        let authenticate =
            |request: reqwest::blocking::RequestBuilder| request.bearer_auth(&session.access_token);
        let receive = |request: reqwest::blocking::RequestBuilder| {
            authenticate(request).send().map_err(|_| ApiError::Network)
        };
        match self {
            Self::Status => {
                let response = receive(http.get(format!("{base}/status")))?;
                // Earlier deployments have no endpoint. Their normal library access still works.
                if response.status() == reqwest::StatusCode::NOT_FOUND {
                    return Ok(Response::Status(Status {
                        available: false,
                        connection: None,
                        pending: false,
                    }));
                }
                Ok(Response::Status(decode_account(response, session)?))
            }
            Self::Connect => {
                let response = receive(http.post(format!("{base}/connect")))?;
                let value: Authorization = decode_account(response, session)?;
                Ok(Response::Connect(validate_authorization_url(
                    &value.authorization_url,
                )?))
            }
            Self::Disconnect => {
                let response = receive(http.post(format!("{base}/disconnect")))?;
                let _: serde_json::Value = decode_account(response, session)?;
                Ok(Response::Disconnect)
            }
            Self::Inbox => {
                let response = receive(http.get(format!("{base}/bookmarks/inbox")))?;
                if response.status() == reqwest::StatusCode::NOT_FOUND {
                    return Ok(Response::Inbox(Page {
                        bookmarks: Vec::new(),
                        next_cursor: None,
                    }));
                }
                Ok(Response::Inbox(decode_account(response, session)?))
            }
            Self::Page(cursor) => {
                let mut request = http.get(format!("{base}/bookmarks"));
                if let Some(cursor) = &cursor {
                    request = request.query(&[("cursor", cursor)]);
                }
                let response = receive(request)?;
                Ok(Response::Page(cursor, decode_account(response, session)?))
            }
            Self::Save {
                workspace,
                post_ids,
            } => {
                let response =
                    receive(http.post(format!("{base}/save")).json(&serde_json::json!({
                        "workspaceId": workspace,
                        "postIds": post_ids,
                    })))?;
                let saved: Saved = decode_account(response, session)?;
                if saved.documents.len() != post_ids.len() {
                    return Err(ApiError::Other(
                        "Savit returned an incomplete import result. Try again.".into(),
                    ));
                }
                Ok(Response::Save(post_ids, saved.documents))
            }
        }
    }
}

fn decode_account<T: serde::de::DeserializeOwned>(
    response: reqwest::blocking::Response,
    session: &Session,
) -> Result<T, ApiError> {
    let result: AccountResponse<T> = client::decode(response)?;
    if session.user.id.as_ref() != Some(&result.user_id) {
        return Err(ApiError::Unauthorized);
    }
    Ok(result.value)
}

fn validate_authorization_url(raw: &str) -> Result<String, ApiError> {
    let invalid =
        || ApiError::Other("Savit returned an unexpected X authorization address.".into());
    let url = reqwest::Url::parse(raw).map_err(|_| invalid())?;
    if url.scheme() != "https"
        || !matches!(url.host_str(), Some("x.com" | "twitter.com"))
        || url.port().is_some()
        || url.path() != "/i/oauth2/authorize"
        || url.query().is_none()
        || url.fragment().is_some()
        || !url.username().is_empty()
        || url.password().is_some()
        || raw.len() > 4096
    {
        return Err(invalid());
    }
    Ok(url.to_string())
}

impl State {
    pub(crate) fn start_x_bookmark_check(&mut self, manual: bool) {
        if self.demo || self.x_bookmark_checking {
            return;
        }
        let Some(session) = self.connection.session.clone() else {
            return;
        };
        self.x_bookmark_checking = true;
        if manual {
            self.x_bookmark_refresh_notice = None;
        }
        let worker = self.worker();
        std::thread::spawn(move || {
            if !worker.active() {
                return;
            }
            let result = client::validate_session(&session).and_then(|_| {
                let mut request = client::cloud_client()?
                    .post(format!(
                        "{}/api/v1/desktop/x/bookmarks/check",
                        session.api_base_url
                    ))
                    .bearer_auth(&session.access_token)
                    .timeout(Duration::from_secs(60));
                if manual {
                    request = request.query(&[("manual", "1")]);
                }
                let response = request.send().map_err(|_| ApiError::Network)?;
                client::decode::<LaunchImport>(response).map(|response| response.imported)
            });
            worker.send(Event::XBookmarkCheckFinished { manual, result });
        });
    }

    pub(crate) fn x_bookmark_check_finished(
        &mut self,
        manual: bool,
        result: Result<usize, ApiError>,
        tx: &mut Tx,
    ) {
        self.x_bookmark_checking = false;
        if matches!(&result, Ok(count) if *count > 0) {
            self.sync.next_sync = Instant::now();
        }
        if manual {
            let message = match result {
                Ok(0) => "No new X bookmarks found".into(),
                Ok(1) => "Imported 1 X bookmark".into(),
                Ok(count) => format!("Imported {count} X bookmarks"),
                Err(error) => error.message(),
            };
            self.x_bookmark_refresh_notice =
                Some((message, Instant::now() + Duration::from_secs(8)));
        }
        self.load_x_bookmark_inbox(tx);
    }

    pub(crate) fn poll_x_bookmark_refresh_notice(&mut self, tx: &mut Tx) -> bool {
        let Some((_, expires)) = &self.x_bookmark_refresh_notice else {
            return false;
        };
        let remaining = expires.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            self.x_bookmark_refresh_notice = None;
            return true;
        }
        tx.wake_after(remaining);
        false
    }

    fn load_x_bookmark_inbox(&mut self, tx: &mut Tx) {
        if !self.demo
            && !self.x_bookmark_checking
            && self.x_bookmarks.connection.is_some()
            && !self.x_bookmarks.pending
            && !self.x_bookmarks.fetched
        {
            self.request_x_bookmarks(Request::Inbox, tx);
        }
    }

    pub(crate) fn open_x_bookmarks(&mut self, tx: &mut Tx) {
        if !crate::commands::Command::ImportXBookmarks.enabled(self) {
            return;
        }
        self.close_capture();
        self.x_bookmarks.reset();
        self.x_bookmarks.open = true;
        self.x_bookmarks.workspace = self.capture_workspace();
        self.dismiss_unfurl();
        self.library.workspace_open = false;
        self.request_x_bookmarks(Request::Status, tx);
    }

    pub(crate) fn close_x_bookmarks(&mut self) {
        // Preserve the acknowledgement when the server may already have saved a batch.
        if !matches!(self.x_bookmarks.working, Some(Operation::Save | Operation::Disconnect)) {
            self.x_bookmarks.reset();
        }
    }

    pub(crate) fn check_x_bookmarks_connection(&mut self, tx: &mut Tx) {
        self.request_x_bookmarks(Request::Status, tx);
    }

    pub(crate) fn connect_x_bookmarks(&mut self, tx: &mut Tx) {
        self.request_x_bookmarks(Request::Connect, tx);
    }

    pub(crate) fn disconnect_x_bookmarks(&mut self, tx: &mut Tx) {
        self.request_x_bookmarks(Request::Disconnect, tx);
    }

    pub(crate) fn fetch_x_bookmarks(&mut self, tx: &mut Tx) {
        if self.x_bookmarks.connection.is_some() && self.x_bookmarks.selected.is_empty() {
            self.request_x_bookmarks(Request::Page(None), tx);
        }
    }

    pub(crate) fn next_x_bookmarks(&mut self, tx: &mut Tx) {
        if let Some(cursor) = self.x_bookmarks.next_cursor.clone() {
            self.request_x_bookmarks(Request::Page(Some(cursor)), tx);
        }
    }

    pub(crate) fn select_x_bookmark(&mut self, post_id: &str) {
        self.x_bookmarks.toggle(post_id);
    }

    pub(crate) fn save_x_bookmarks(&mut self, tx: &mut Tx) {
        let picker = &self.x_bookmarks;
        if picker.selected.is_empty() || picker.connection.is_none() {
            return;
        }
        let Some(workspace) = picker.workspace.as_ref().filter(|id| {
            self.library
                .workspaces
                .iter()
                .any(|workspace| &workspace.id == *id)
        }) else {
            self.x_bookmarks.error = Some("Choose a workspace for these bookmarks.".into());
            return;
        };
        let post_ids = picker
            .bookmarks
            .iter()
            .filter(|bookmark| picker.selected.contains(&bookmark.post_id))
            .map(|bookmark| bookmark.post_id.clone())
            .collect();
        self.request_x_bookmarks(
            Request::Save {
                workspace: workspace.clone(),
                post_ids,
            },
            tx,
        );
    }

    fn request_x_bookmarks(&mut self, request: Request, tx: &mut Tx) {
        let picker = &mut self.x_bookmarks;
        if !picker.open || picker.working.is_some() || self.connection.busy {
            return;
        }
        let Some(session) = self.connection.session.clone() else {
            return;
        };
        let operation = request.operation();
        if operation == Operation::Disconnect {
            self.reader.x_previews.disk_generation.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        }
        let generation = picker.generation;
        picker.working = Some(operation);
        picker.error = None;
        picker.workspace_open = false;
        if matches!(operation, Operation::Connect | Operation::Disconnect) {
            picker.notice = None;
        }
        tx.instant();
        if self.demo {
            return;
        }
        let worker = self.worker();
        std::thread::spawn(move || {
            if !worker.active() {
                return;
            }
            let result = request.send(&session);
            if matches!(result, Ok(Response::Disconnect))
                && let Ok(cache) = Cache::for_session(&session)
            {
                let _ = cache.access(&|| worker.active(), |store| store.clear_x_sources());
            }
            if let Ok(Response::Save(_, documents)) = &result
                && let Ok(cache) = Cache::for_session(&session)
            {
                let _ = cache.access(&|| worker.active(), |store| {
                    store.upsert_documents(documents)
                });
            }
            worker.send(Event::XBookmarks(generation, result));
        });
    }

    pub(crate) fn x_bookmarks_received(
        &mut self,
        generation: u64,
        result: Result<Response, ApiError>,
        tx: &mut Tx,
    ) {
        if !self.x_bookmarks.open || self.x_bookmarks.generation != generation {
            return;
        }
        let picker = &mut self.x_bookmarks;
        picker.working = None;
        let now = Instant::now();
        match result {
            Ok(Response::Status(status)) => {
                picker.apply_status(status, now);
                self.load_x_bookmark_inbox(tx);
            }
            Ok(Response::Connect(url)) => {
                picker.pending = true;
                picker.deadline = Some(now + AUTHORIZATION_TTL);
                picker.poll_at = Some(now + POLL_INTERVAL);
                if webbrowser::open(&url).is_err() {
                    picker.error = Some("Couldn’t open your browser. Try connecting again.".into());
                    picker.pending = false;
                    picker.poll_at = None;
                    picker.deadline = None;
                }
            }
            Ok(Response::Disconnect) => {
                picker.connection = None;
                picker.pending = false;
                picker.poll_at = None;
                picker.deadline = None;
                picker.clear_bookmarks();
                self.reader.x_previews.invalidate();
                self.sync.next_sync = now;
                tx.focus("x-bookmark-connect", false);
            }
            Ok(Response::Inbox(page)) => {
                let count = page.bookmarks.len();
                if count > 0 {
                    picker.apply_page(None, page);
                    picker.showing_inbox = true;
                    picker.notice = Some(if count == 1 {
                        "1 new bookmark to import.".into()
                    } else {
                        format!("{count} new bookmarks to import.")
                    });
                }
            }
            Ok(Response::Page(cursor, page)) => {
                if cursor.is_none() {
                    tx.scroll_to_instant("x-bookmark-list", 0.0, 0.0);
                }
                picker.apply_page(cursor, page);
                self.reader.x_previews.invalidate();
            }
            Ok(Response::Save(post_ids, documents)) => {
                let count = documents.len();
                let imported: HashSet<_> = post_ids.into_iter().collect();
                for bookmark in &mut picker.bookmarks {
                    bookmark.saved |= imported.contains(&bookmark.post_id);
                }
                picker.selected.clear();
                picker.notice = Some(if count == 1 {
                    "Saved 1 bookmark.".into()
                } else {
                    format!("Saved {count} bookmarks.")
                });
                for document in documents {
                    if !self.deletion.pending.contains_key(&document.id) {
                        self.library.insert_document(document);
                    }
                }
                self.invalidate_source_search();
                self.sync.next_sync = now;
            }
            Err(ApiError::Unauthorized) => {
                self.fail(ApiError::Unauthorized);
            }
            Err(error) => {
                picker.error = Some(error.message());
                if picker.pending {
                    picker.poll_at = Some(now + Duration::from_secs(5));
                }
            }
        }
        tx.instant();
    }

    pub(crate) fn poll_x_bookmarks(&mut self, tx: &mut Tx) -> bool {
        let picker = &mut self.x_bookmarks;
        if !picker.open || self.demo {
            return false;
        }
        let now = Instant::now();
        let mut changed = false;
        if let Some(expires) = picker.preview_expires_at {
            if expires <= now {
                picker.preview_expires_at = None;
                for bookmark in &mut picker.bookmarks {
                    bookmark.text = None;
                    bookmark.author = None;
                }
                changed = true;
            } else {
                tx.wake_after(expires - now);
            }
        }
        if picker.working.is_some() {
            return changed;
        }
        let Some(at) = picker.poll_at else {
            return changed;
        };
        if picker.deadline.is_some_and(|deadline| now >= deadline) {
            picker.pending = false;
            picker.poll_at = None;
            picker.deadline = None;
            picker.notice = Some("The X connection timed out. Connect again to continue.".into());
            return true;
        }
        if now >= at {
            picker.poll_at = None;
            self.check_x_bookmarks_connection(tx);
            true
        } else {
            tx.wake_after(at - now);
            changed
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bookmark(id: &str) -> Bookmark {
        Bookmark {
            post_id: id.into(),
            url: format!("https://x.com/i/web/status/{id}"),
            text: Some("A saved post".into()),
            author: Some("author".into()),
            saved: false,
        }
    }

    #[test]
    fn x_bookmark_menu_refresh_reports_results_and_schedules_library_sync() {
        let (title, menu, _, _) = crate::commands::Command::RefreshXBookmarks.metadata();
        assert_eq!((title, menu), ("Refresh X Bookmarks", "File"));
        let mut state = State::default();
        state.x_bookmark_checking = true;
        state.x_bookmark_check_finished(true, Ok(2), &mut Tx::default());
        assert!(!state.x_bookmark_checking);
        assert!(state.sync.next_sync <= Instant::now());
        let (notice, expires) = state.x_bookmark_refresh_notice.as_mut().unwrap();
        assert_eq!(notice, "Imported 2 X bookmarks");
        *expires = Instant::now();
        assert!(state.poll_x_bookmark_refresh_notice(&mut Tx::default()));
        assert!(state.x_bookmark_refresh_notice.is_none());
    }

    #[test]
    fn x_bookmarks_pages_keep_selection_and_remove_overlap() {
        let mut picker = Picker::default();
        picker.apply_page(
            None,
            Page {
                bookmarks: vec![bookmark("1"), bookmark("2")],
                next_cursor: Some("page".into()),
            },
        );
        picker.toggle("2");
        picker.apply_page(
            Some("page".into()),
            Page {
                bookmarks: vec![bookmark("2"), bookmark("3")],
                next_cursor: Some("page".into()),
            },
        );
        assert_eq!(
            picker
                .bookmarks
                .iter()
                .map(|bookmark| bookmark.post_id.as_str())
                .collect::<Vec<_>>(),
            ["1", "2", "3"]
        );
        assert!(picker.selected.contains("2"));
        assert!(picker.next_cursor.is_none());
    }

    #[test]
    fn x_bookmarks_discard_rows_when_the_connection_changes() {
        let mut picker = Picker::default();
        let account = |id: &str| Account {
            username: "reader".into(),
            user_id: id.into(),
        };
        let now = Instant::now();
        picker.apply_status(
            Status {
                available: true,
                connection: Some(account("1")),
                pending: false,
            },
            now,
        );
        picker.bookmarks.push(bookmark("2"));
        picker.toggle("2");
        picker.apply_status(
            Status {
                available: true,
                connection: Some(account("3")),
                pending: false,
            },
            now,
        );
        assert!(picker.bookmarks.is_empty());
        assert!(picker.selected.is_empty());
    }

    #[test]
    fn x_bookmarks_authorization_requires_an_exact_x_endpoint() {
        assert!(
            validate_authorization_url("https://x.com/i/oauth2/authorize?state=example").is_ok()
        );
        for url in [
            "https://x.com.example.org/i/oauth2/authorize?state=example",
            "https://x.com/redirect?state=example",
            "https://x.com:444/i/oauth2/authorize?state=example",
            "https://u:p@x.com/i/oauth2/authorize?state=example",
            "http://x.com/i/oauth2/authorize?state=example",
        ] {
            assert!(validate_authorization_url(url).is_err(), "{url}");
        }
    }

    #[test]
    fn x_bookmarks_stale_response_cannot_reopen_a_closed_picker() {
        let mut state = State::default();
        state.x_bookmarks.open = true;
        let generation = state.x_bookmarks.generation;
        state.close_x_bookmarks();
        state.x_bookmarks.open = true;
        state.x_bookmarks_received(
            generation,
            Ok(Response::Status(Status {
                available: true,
                connection: None,
                pending: true,
            })),
            &mut Tx::default(),
        );
        assert!(!state.x_bookmarks.pending);
        assert!(state.x_bookmarks.available.is_none());
    }

    #[test]
    fn x_bookmark_launch_results_feed_the_picker_without_saving_documents() {
        let mut state = State::default();
        crate::library_scene(&mut state);
        let documents = state.library.documents.len();
        state.x_bookmarks.open = true;
        state.x_bookmarks.workspace = Some("research".into());
        let generation = state.x_bookmarks.generation;
        let mut tx = Tx::default();
        state.x_bookmarks_received(
            generation,
            Ok(Response::Inbox(Page {
                bookmarks: vec![bookmark("1"), bookmark("2")],
                next_cursor: None,
            })),
            &mut tx,
        );
        assert!(state.x_bookmarks.fetched);
        assert_eq!(
            state.x_bookmarks.notice.as_deref(),
            Some("2 new bookmarks to import.")
        );
        assert_eq!(state.x_bookmarks.workspace.as_deref(), Some("research"));
        assert_eq!(state.library.documents.len(), documents);
        state.select_x_bookmark("2");
        assert!(state.x_bookmarks.selected.contains("2"));
    }

    #[test]
    fn x_bookmarks_native_picker_imports_into_the_selected_workspace() {
        use rune::{Env, Key, KeyEvent, Mods, Runtime};

        fn click(runtime: &mut Runtime<State>, key: &str) {
            let (x, y) = runtime.find(key).unwrap_or_else(|| panic!("missing {key}"));
            runtime.pointer_move(x, y);
            runtime.pointer_down(x, y);
            runtime.pointer_up(x, y);
            runtime.frame(0.2);
        }

        for dark in [false, true] {
            let mut state = State::default();
            crate::library_scene(&mut state);
            let mut runtime =
                Runtime::new(state, crate::ui::view, (780.0, 560.0), Env::new(dark, 1.0));
            runtime.on_key = Some(crate::on_key);
            runtime.poll = Some(crate::poll);
            runtime.frame(0.0);
            runtime.update(|state, tx| state.open_capture(tx));
            runtime.frame(0.2);
            click(&mut runtime, "capture-import-x");
            assert!(!runtime.state.capture.open);
            assert!(runtime.state.x_bookmarks.open);
            let generation = runtime.state.x_bookmarks.generation;
            let worker = runtime.state.worker();
            let mut saved = bookmark("2");
            saved.saved = true;
            worker.send(Event::XBookmarks(
                generation,
                Ok(Response::Status(Status {
                    available: true,
                    connection: Some(Account {
                        username: "reader".into(),
                        user_id: "10".into(),
                    }),
                    pending: false,
                })),
            ));
            runtime.frame(0.2);
            click(&mut runtime, "x-bookmark-fetch");
            assert_eq!(runtime.state.x_bookmarks.working, Some(Operation::Page));
            worker.send(Event::XBookmarks(
                generation,
                Ok(Response::Page(
                    None,
                    Page {
                        bookmarks: vec![bookmark("1"), saved],
                        next_cursor: Some("next".into()),
                    },
                )),
            ));
            runtime.frame(0.2);
            click(&mut runtime, "x-bookmark-2");
            assert!(runtime.state.x_bookmarks.selected.is_empty());
            runtime.update(|_, tx| tx.focus("x-bookmark-1", true));
            runtime.frame(0.0);
            runtime.key(KeyEvent {
                key: Key::Text(" ".into()),
                mods: Mods::default(),
            });
            runtime.frame(0.2);
            assert!(runtime.state.x_bookmarks.selected.contains("1"));
            click(&mut runtime, "x-bookmark-workspace-trigger");
            let research = runtime
                .elements()
                .into_iter()
                .find(|element| {
                    element.role == "option" && element.label.as_deref() == Some("Research")
                })
                .expect("Research option");
            click(&mut runtime, research.key.as_deref().unwrap());
            assert_eq!(
                runtime.state.x_bookmarks.workspace.as_deref(),
                Some("research")
            );
            click(&mut runtime, "x-bookmark-save");
            assert_eq!(runtime.state.x_bookmarks.working, Some(Operation::Save));
            let document = Document {
                id: "new-bookmark".into(),
                title: "X post by @reader".into(),
                kind: "web_article".into(),
                source_url: Some("https://x.com/i/web/status/1".into()),
                workspace_id: Some("research".into()),
                ..Default::default()
            };
            worker.send(Event::XBookmarks(
                generation,
                Ok(Response::Save(vec!["1".into()], vec![document])),
            ));
            runtime.frame(0.2);
            assert!(runtime.state.x_bookmarks.bookmarks[0].saved);
            assert_eq!(
                runtime.state.x_bookmarks.notice.as_deref(),
                Some("Saved 1 bookmark.")
            );
            assert_eq!(
                runtime
                    .state
                    .library
                    .document("new-bookmark")
                    .and_then(|doc| doc.workspace_id.as_deref()),
                Some("research")
            );
            runtime.key(KeyEvent {
                key: Key::Escape,
                mods: Mods::default(),
            });
            runtime.frame(0.2);
            assert!(!runtime.state.x_bookmarks.open);
        }
    }
}
