//! The desktop owns link intake, job receipts, and the resulting document.
mod providers;
mod saved;
mod youtube;

use crate::{
    Cache, Document, Event, State, Tx, Worker,
    capture::LinkAction,
    import_feedback::{Phase, Receipt, Source},
};
use std::{
    collections::{HashMap, VecDeque},
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

#[derive(Clone)]
pub(crate) struct Job {
    pub id: String,
    pub workspace: String,
    pub url: String,
    pub created_at: i64,
    pub remote_job: Option<String>,
    pub poll_after: i64,
    pub error: Option<String>,
}

pub(crate) struct Published {
    pub document: Document,
    pub source: Option<String>,
}

#[derive(Default)]
pub(crate) struct LocalLinks {
    loaded: bool,
    busy: bool,
    writing: bool,
    jobs: Vec<Job>,
    work: VecDeque<Work>,
    backoff: Option<Instant>,
    artwork_running: bool,
    artwork_attempts: HashMap<String, Instant>,
    pub key: crate::processing_keys::KeySettings,
    #[cfg(test)]
    fetch: Option<Fetch>,
}

type Fetch = fn(&Job) -> Result<providers::Outcome, providers::Failure>;

enum Work {
    Load,
    Add(Job, LinkAction),
    Process(Job),
    Retry(String),
    Discard(String),
}

pub(crate) struct Finished {
    jobs: Option<Vec<Job>>,
    notice: Option<String>,
    discarded: Option<String>,
    published: Option<Published>,
    error: Option<String>,
}


pub(crate) fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as i64
}

pub(crate) fn is_youtube(url: &str) -> bool {
    reqwest::Url::parse(url.trim())
        .is_ok_and(|url| url.host_str().is_some_and(crate::youtube::is_host))
}

impl Job {
    pub(crate) fn document(&self, saved_link: bool) -> Document {
        let source_key = if saved_link {
            format!("document:saved-link:{}", self.id)
        } else {
            format!("local-link:{}", self.id)
        };
        Document {
            id: self.id.clone(),
            title: saved_title(&self.url),
            kind: if is_youtube(&self.url) {
                "youtube"
            } else {
                "web_article"
            }
            .into(),
            source_url: Some(self.url.clone()),
            source_key,
            sidecar_revision: "local".into(),
            created_at: self.created_at,
            updated_at: if saved_link { self.created_at } else { now_ms().max(self.created_at) },
            workspace_id: Some(self.workspace.clone()),
            ..Default::default()
        }
    }
}

pub(crate) fn saved_title(url: &str) -> String {
    crate::ui::http_host(url).unwrap_or_else(|| "Saved link".into())
}

impl State {
    pub(crate) fn request_local_link_artwork(&mut self) {
        let Some(cache) = self.local_library.clone() else {
            return;
        };
        if self.demo
            || self.connection.busy
            || self.library.trash
            || self.page != crate::state::Page::Library
            || self.local_links.artwork_running
        {
            return;
        }
        let attempts = &mut self.local_links.artwork_attempts;
        attempts.retain(|_, at| at.elapsed() < Duration::from_secs(60));
        let mut ids = if self.is_gallery() {
            self.gallery.visible.iter().take(48)
        } else {
            self.reader.selected.as_slice().iter().take(1)
        };
        let Some((id, url)) = ids.find_map(|id| {
            let document = self.library.document(id)?;
            let url = document.source_url.as_ref()?;
            (document.is_saved_link()
                && document.thumbnail_url.is_none()
                && document.trashed_at.is_none()
                && !self.local_links.artwork_attempts.contains_key(id))
            .then(|| (id.clone(), url.clone()))
        }) else {
            return;
        };
        self.local_links
            .artwork_attempts
            .insert(id.clone(), Instant::now());
        self.local_links.artwork_running = true;
        let worker = self.worker();
        std::thread::spawn(move || {
            let preview = saved::enrich(&cache, &id, &url, &|| worker.active());
            worker.send(Event::LocalLinkArtwork(preview));
        });
    }

    pub(crate) fn local_link_artwork_received(&mut self, document: Option<Document>) {
        self.local_links.artwork_running = false;
        if let Some(document) = document
            && self.library.update_document(document)
        {
            if self.is_gallery()
                && let Some(style) = self.gallery.image_style
            {
                self.request_gallery_images(self.gallery.visible.clone(), style);
            } else {
                self.request_reader_images();
            }
        }
        self.request_local_link_artwork();
    }

    pub(crate) fn local_links_waiting_for_disk(&self) -> bool {
        self.local_links.writing || !self.local_links.work.is_empty()
    }

    pub(crate) fn queue_local_link(
        &mut self,
        url: String,
        workspace: String,
        action: LinkAction,
        tx: &mut Tx,
    ) -> bool {
        if self.local_links.work.len() >= 64 {
            self.import_feedback.rejection = Some((
                "Link queue is full".into(),
                "Wait for a link to save, then try again.".into(),
            ));
            tx.instant();
            return false;
        }
        let job = Job {
            id: format!("link-{}", crate::capture::new_request_id()),
            workspace,
            url,
            created_at: now_ms(),
            remote_job: None,
            poll_after: 0,
            error: None,
        };
        self.import_feedback.rejection = None;
        self.local_links.work.push_back(Work::Add(job, action));
        tx.instant();
        true
    }

    pub(crate) fn retry_local_link(&mut self, id: &str, tx: &mut Tx) {
        if !self
            .import_feedback
            .get(id)
            .is_some_and(|entry| entry.is_link() && entry.phase == Phase::Failed)
        {
            return;
        }
        self.local_links.work.push_back(Work::Retry(id.to_owned()));
        self.import_feedback.set(id, Phase::Queued, None, false);
        tx.instant();
    }

    pub(crate) fn can_discard_local_link(&self, receipt: &Receipt) -> bool {
        self.is_local_library()
            && receipt.is_link()
            && receipt.phase == Phase::Failed
            && receipt.document.is_none()
    }

    pub(crate) fn discard_local_link(&mut self, id: &str, tx: &mut Tx) {
        if !self
            .import_feedback
            .get(id)
            .is_some_and(|entry| self.can_discard_local_link(entry))
        {
            return;
        }
        self.local_links
            .work
            .push_back(Work::Discard(id.to_owned()));
        self.import_feedback.set(id, Phase::Discarding, None, false);
        tx.instant();
    }

    pub(crate) fn poll_local_links(&mut self, tx: &mut Tx) -> bool {
        let Some(cache) = self.local_library.clone() else {
            return false;
        };
        if self.demo || self.connection.busy || self.local_links.busy {
            return false;
        }
        if let Some(at) = self.local_links.backoff
            && at > Instant::now()
        {
            tx.wake_after(at.saturating_duration_since(Instant::now()));
            return false;
        }
        let next = self.local_links.work.pop_front().or_else(|| {
            if !self.local_links.loaded {
                return Some(Work::Load);
            }
            let now = now_ms();
            let next = self
                .local_links
                .jobs
                .iter()
                .filter(|job| job.error.is_none())
                .min_by_key(|job| job.poll_after);
            if let Some(job) = next {
                if job.poll_after <= now {
                    return Some(Work::Process(job.clone()));
                }
                tx.wake_after(Duration::from_millis(
                    job.poll_after.saturating_sub(now) as u64
                ));
            }
            None
        });
        let Some(next) = next else {
            return false;
        };
        if let Work::Process(job) = &next {
            self.import_feedback
                .set(&job.id, Phase::Extracting, None, false);
        }
        self.local_links.writing =
            matches!(&next, Work::Add(..) | Work::Retry(_) | Work::Discard(_));
        self.local_links.busy = true;
        let worker = self.worker();
        let fetch = providers::fetch;
        #[cfg(test)]
        let fetch = self.local_links.fetch.unwrap_or(fetch);
        std::thread::spawn(move || run(worker, cache, next, fetch));
        true
    }

    pub(crate) fn local_link_finished(&mut self, finished: Finished, tx: &mut Tx) {
        self.local_links.busy = false;
        self.local_links.writing = false;
        if let Some(jobs) = finished.jobs {
            self.local_links.loaded = true;
            for job in &jobs {
                self.local_link_receipt(job);
                let phase = if job.error.is_some() {
                    Phase::Failed
                } else if job.remote_job.is_some() {
                    Phase::Extracting
                } else {
                    Phase::Queued
                };
                self.import_feedback
                    .set(&job.id, phase, job.error.clone(), job.error.is_some());
            }
            if let Some(id) = &finished.discarded {
                self.import_feedback.remove_pending(id);
            }
            self.local_links.jobs = jobs;
        }
        if let Some(Published { document, source }) = finished.published {
            let id = document.id.clone();
            let phase = self.import_feedback.get(&id).filter(|_| self.local_links.jobs.iter().any(|job| job.id == id))
                .map_or(Phase::Ready, |receipt| receipt.phase);
            if phase != Phase::Failed {
                self.import_feedback.acknowledge(&id, &document, phase);
            }
            let key = document.source_key.clone();
            self.library.insert_document(document);
            if let Some(source) = source {
                self.source_received(id.clone(), key, source, tx);
            }
            if self.reader.selected.is_none()
                && self
                    .library
                    .document(&id)
                    .is_some_and(|doc| self.library.visible(doc))
            {
                self.restore_selection(id);
            }
            self.gallery.image_style = None;
        }
        if let Some(id) = finished.notice
            && let Some(receipt) = self.import_feedback.get(&id)
        {
            self.import_feedback.notify(receipt.batch);
        }
        self.local_links.backoff = finished.error.map(|error| {
            self.import_feedback.rejection = Some(("Couldn’t update link import".into(), error));
            Instant::now() + Duration::from_secs(3)
        });
        tx.instant();
    }

    fn local_link_receipt(&mut self, job: &Job) {
        if self.import_feedback.get(&job.id).is_some() {
            return;
        }
        let batch = self.import_feedback.begin_batch();
        let document = self.library.document(&job.id).filter(|doc| doc.is_saved_link()).cloned();
        self.import_feedback.add(Receipt {
            id: job.id.clone(),
            batch,
            workspace: job.workspace.clone(),
            title: job.document(false).title,
            source: Source::Link {
                url: job.url.clone(),
                request: None,
                action: LinkAction::Import,
                background: true,
            },
            phase: Phase::Queued,
            error: None,
            document: None,
            retryable: false,
        });
        if let Some(document) = document {
            self.import_feedback.acknowledge(&job.id, &document, Phase::Queued);
        }
    }
}

fn run(worker: Worker, cache: Cache, work: Work, fetch: Fetch) {
    let mut finished = Finished {
        jobs: None,
        notice: None,
        discarded: None,
        published: None,
        error: None,
    };
    let active = || worker.active();
    let result = (|| -> Result<(), crate::ApiError> {
        match work {
            Work::Load => {}
            Work::Add(job, LinkAction::Import) => {
                if let Some((id, document)) = cache.access(&active, |store| {
                    let id = store.enqueue_local_link(&job)?;
                    let document = store.local_link_document(&id)?;
                    Ok((id, document))
                })? {
                    finished.notice = Some(id);
                    finished.published = document.map(|document| Published { document, source: None });
                }
            }
            Work::Add(job, LinkAction::Save) => {
                let saved = Published {
                    document: job.document(true),
                    source: None,
                };
                if let Some(Some(document)) = cache.access(&active, |store| store.publish_local_link(&saved))? {
                    finished.published = Some(Published { document, source: None });
                }
            }
            Work::Retry(id) => {
                cache.access(&active, |store| store.retry_local_link(&id))?;
                finished.notice = Some(id);
            }
            Work::Discard(id) => {
                cache.access(&active, |store| store.discard_local_link(&id))?;
                finished.discarded = Some(id);
            }
            Work::Process(job) => {
                finished.published = process(&cache, &active, job, fetch)?;
            }
        }
        Ok(())
    })();
    match cache.access(&active, |store| store.local_link_jobs()) {
        Ok(jobs) => finished.jobs = jobs,
        Err(error) => finished.error = Some(error.message()),
    }
    if let Err(error) = result {
        finished.error = Some(error.message());
    }
    worker.send(Event::LocalLink(finished));
}

fn process(
    cache: &Cache,
    active: &impl Fn() -> bool,
    mut job: Job,
    fetch: impl FnOnce(&Job) -> Result<providers::Outcome, providers::Failure>,
) -> Result<Option<Published>, crate::ApiError> {
    if !active()
        || (job.remote_job.is_none()
            && cache.access(active, |store| store.claim_local_link(&job))? != Some(true))
    {
        return Ok(None);
    }
    match fetch(&job) {
        Ok(providers::Outcome::Ready(result)) => {
            let mut document = job.document(false);
            document.title = result.title;
            document.thumbnail_url = result.cover;
            document.x_content = result.x_content;
            let published = Published {
                document,
                source: Some(result.text),
            };
            if let Some(Some(document)) = cache.access(active, |store| store.publish_local_link(&published))? {
                return Ok(Some(Published { document, source: published.source }));
            }
        }
        Ok(providers::Outcome::Pending(remote_job)) => {
            job.remote_job = Some(remote_job);
            job.poll_after = now_ms() + 2_000;
            cache.access(active, |store| store.update_local_link_job(&job))?;
        }
        Err(failure) => {
            if failure.job_ended {
                job.remote_job = None;
            }
            job.error = Some(failure.message);
            cache.access(active, |store| store.update_local_link_job(&job))?;
        }
    }
    Ok(None)
}

#[cfg(test)]
mod tests {
    use super::*;
    use reqwest::StatusCode;
    use serde_json::json;

    const ARTICLE: &str = "https://example.org/field-guide";
    const VIDEO: &str = "https://www.youtube.com/watch?v=dQw4w9WgXcQ";
    const ARTICLE_BODY: &str = "## Field guide\n\nThe juniper grove is north of the river.";
    const VIDEO_BODY: &str = "Welcome back to the observatory.";
    const REMOTE_JOB: &str = "job-abc";

    fn fixtures(job: &Job) -> Result<providers::Outcome, providers::Failure> {
        match (job.url.as_str(), job.remote_job.as_deref()) {
            (ARTICLE, None) => providers::article(
                StatusCode::OK,
                json!({"title": "Field guide", "markdown": ARTICLE_BODY}),
                ARTICLE,
            ),
            (VIDEO, None) => {
                youtube::transcript(StatusCode::ACCEPTED, &json!({"jobId": REMOTE_JOB}), None)
            }
            (VIDEO, Some(REMOTE_JOB)) => youtube::transcript(
                StatusCode::OK,
                &json!({"status": "completed", "result": {"content": [
                    {"text": "Welcome back", "offset": 0, "duration": 800},
                    {"text": "to the observatory.", "offset": 800, "duration": 1400}
                ]}}),
                Some(REMOTE_JOB),
            ),
            _ => panic!("Unexpected provider request"),
        }
    }

    fn wait(state: &mut State, ready: impl Fn(&State) -> bool) {
        let started = Instant::now();
        let mut tx = Tx::default();
        while started.elapsed() < Duration::from_secs(15) {
            crate::application::poll(state, started.elapsed().as_secs_f64(), &mut tx);
            if ready(state) {
                return;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        panic!(
            "Link import did not finish: {:?}; selected={:?}, reader={:?}, search={:?}, transcript={}",
            state.import_feedback.rejection,
            state.reader.selected,
            state.reader.source,
            state.search.hits,
            state.reader.transcript_open,
        );
    }

    fn open(cache: &Cache, fetch: Fetch) -> State {
        let mut state = State::default();
        state.local_links.fetch = Some(fetch);
        state.open_local_library(cache.clone());
        wait(&mut state, State::can_import_files);
        state
    }

    fn paste(state: State, url: &str) -> State {
        let mut runtime = rune::Runtime::new(
            state,
            crate::ui::view,
            (1120.0, 760.0),
            rune::Env::new(false, 1.0),
        );
        runtime.frame(0.0);
        assert!(runtime.find("gallery-local-link").is_some());
        runtime.paste_content(rune::ClipboardContent::new(url));
        runtime.frame(0.0);
        runtime.state
    }

    #[test]
    fn local_link_paste_and_drop_publish_and_resume_youtube_jobs_after_reopen() {
        let directory = tempfile::tempdir().unwrap();
        let cache = Cache::local_at(directory.path().to_owned());
        let mut state = paste(open(&cache, fixtures), ARTICLE);
        wait(&mut state, |state| state.library.documents.first().is_some_and(|doc| !doc.is_saved_link()));
        let article_id = state.library.documents[0].id.clone();
        assert_eq!(state.library.documents[0].title, "Field guide");
        let workspace = "local-observatory";
        let mut tx = Tx::default();
        state.write_organization_operation(crate::organization::Operation::WorkspaceCreate {
            name: "Observatory".into(), request_id: workspace.into(),
        }, &mut tx);
        wait(&mut state, |state| state.library.workspace.as_deref() == Some(workspace));
        let mut runtime = rune::Runtime::new(
            state, crate::ui::view, (1120.0, 760.0), rune::Env::new(false, 1.0),
        );
        runtime.frame(0.0);
        runtime.drop_urls(vec![VIDEO.into()], Some((840.0, 260.0)));
        runtime.frame(0.0);
        let mut state = runtime.state;
        wait(&mut state, |state| {
            state
                .local_links
                .jobs
                .iter()
                .any(|job| job.remote_job.as_deref() == Some(REMOTE_JOB))
        });
        let video_id = state.local_links.jobs[0].id.clone();
        drop(state);

        let mut state = open(&cache, |job| {
            assert_eq!(job.remote_job.as_deref(), Some(REMOTE_JOB));
            fixtures(job)
        });
        wait(&mut state, |state| state.library.documents.len() == 2);
        drop(state);

        let mut state = open(&cache, |_| {
            panic!("Completed links should reopen without providers")
        });
        assert!(state.connection.session.is_none());
        assert!(state.library.document(&video_id).unwrap().is_transcript());
        assert_eq!(state.library.document(&video_id).unwrap().workspace_id.as_deref(), Some(workspace));
        assert_eq!(state.library.document(&article_id).unwrap().workspace_id.as_deref(), Some(crate::store::LOCAL_WORKSPACE_ID));
        state.switch_workspace(None, &mut tx);
        for (id, query, source) in [
            (&article_id, "juniper", ARTICLE_BODY),
            (&video_id, "observatory", VIDEO_BODY),
        ] {
            assert_eq!(
                cache
                    .access(&|| true, |store| store.read_source(id))
                    .unwrap()
                    .flatten()
                    .as_deref(),
                Some(source)
            );
            state.search.edit = rune::TextEdit::new(query);
            wait(&mut state, |s| {
                s.search.hits.as_ref().is_some_and(|hits| hits.contains(id))
            });
            state.open_gallery_document(id.clone(), &mut tx);
            wait(&mut state, |s| {
                s.reader.selected.as_ref() == Some(id)
                    && s.reader
                        .source
                        .as_deref()
                        .is_some_and(|body| body.contains(query))
            });
        }
        assert_eq!(
            cache
                .access(&|| true, |store| Ok(store.local_link_jobs()?.len()))
                .unwrap(),
            Some(0)
        );
    }

    #[test]
    fn interrupted_paid_submission_requires_retry_or_discard_after_reopen() {
        let directory = tempfile::tempdir().unwrap();
        let cache = Cache::local_at(directory.path().to_owned());
        let job = Job {
            id: "test-interrupted-link".into(),
            workspace: crate::store::LOCAL_WORKSPACE_ID.into(),
            url: VIDEO.into(),
            created_at: now_ms(),
            remote_job: None,
            poll_after: 0,
            error: None,
        };
        cache
            .access(&|| true, |store| {
                store.enqueue_local_link(&job)?;
                assert!(store.claim_local_link(&job)?);
                assert!(!store.claim_local_link(&job)?);
                Ok(())
            })
            .unwrap();
        let mut state = open(&cache, |_| {
            panic!("An interrupted submission needs an explicit retry")
        });
        wait(&mut state, |s| {
            s.local_links.loaded && s.import_feedback.get(&job.id).is_some()
        });
        let receipt = state.import_feedback.get(&job.id).unwrap();
        assert!(receipt.error.as_ref().unwrap().contains("interrupted"));
        assert!(receipt.retryable && state.can_discard_local_link(receipt));
        state.discard_local_link(&job.id, &mut Tx::default());
        wait(&mut state, |s| s.import_feedback.get(&job.id).is_none());
        assert!(state.local_links.jobs.is_empty());
    }

    #[test]
    fn saved_link_preview_and_article_fixtures_are_independent() {
        let fixtures: Vec<serde_json::Value> = serde_json::from_str(include_str!(
            "../fixtures/imports/saved-link-v1.json"
        )).unwrap();
        for fixture in fixtures {
            let url = fixture["url"].as_str().unwrap();
            let preview = crate::unfurl::parse(fixture["html"].as_str().unwrap(), &reqwest::Url::parse(url).unwrap());
            assert_eq!(preview.title, fixture["title"].as_str().unwrap());
            assert_eq!(preview.description.as_deref(), fixture["description"].as_str());
            assert_eq!(preview.image.as_deref(), fixture["coverUrl"].as_str());
            let article = &fixture["article"];
            if !article.is_null() {
                let result = providers::article(StatusCode::OK, article.clone(), url);
                if article["contentStatus"] == "preview" {
                    assert!(result.is_err());
                } else {
                    assert!(matches!(result, Ok(providers::Outcome::Ready(content))
                        if Some(content.text.as_str()) == article["markdown"].as_str()));
                }
            }
        }
    }

    #[test]
    fn failed_article_reopens_as_a_link_and_retry_publishes_to_the_same_document() {
        let directory = tempfile::tempdir().unwrap();
        let cache = Cache::local_at(directory.path().to_owned());
        let mut state = paste(open(&cache, |_| Err(providers::Failure::new("Article unavailable"))), ARTICLE);
        wait(&mut state, |state| state.local_links.jobs.iter().any(|job| job.error.is_some()));
        let document = state.library.documents[0].clone();
        assert!(document.is_saved_link());
        assert!(state.can_open_original(&document.id));
        assert!(cache.access(&|| true, |store| Ok(store.read_source(&document.id)?.is_none())).unwrap().unwrap());
        drop(state);

        let mut state = open(&cache, fixtures);
        wait(&mut state, |state| state.import_feedback.document_receipt(&document.id)
            .is_some_and(|receipt| receipt.retryable));
        state.retry_local_link(&document.id, &mut Tx::default());
        wait(&mut state, |state| state.library.document(&document.id)
            .is_some_and(|doc| !doc.is_saved_link()));
        assert_eq!(state.library.documents.len(), 1);
        assert_eq!(state.reader.sources[&document.id].1, ARTICLE_BODY);
    }

    #[test]
    fn provider_preview_and_expired_job_are_not_published() {
        assert!(
            providers::article(
                StatusCode::OK,
                json!({"markdown": "# Preview", "contentStatus": "preview"}),
                ARTICLE
            )
            .is_err()
        );
        assert!(matches!(
            youtube::transcript(StatusCode::NOT_FOUND, &json!(null), Some(REMOTE_JOB)),
            Err(providers::Failure {
                job_ended: true,
                ..
            })
        ));
        assert!(
            youtube::transcript(StatusCode::ACCEPTED, &json!({"jobId": "../invalid"}), None)
                .is_err()
        );
    }

    #[test]
    fn saved_link_artwork_survives_metadata_edits_without_creating_article_content() {
        let directory = tempfile::tempdir().unwrap();
        let cache = Cache::local_at(directory.path().to_owned());
        let job = Job {
            id: "test-saved-link-artwork".into(),
            workspace: crate::store::LOCAL_WORKSPACE_ID.into(),
            url: ARTICLE.into(),
            created_at: now_ms(),
            remote_job: None,
            poll_after: 0,
            error: None,
        };
        let document = job.document(true);
        let artwork = "https://example.org/preview.png";
        let parsed = crate::unfurl::parse(
            r#"<html><head><title>Field guide overview</title>
            <meta name="description" content="The saved link description.">
            <meta property="og:image" content="/preview.png"></head></html>"#,
            &reqwest::Url::parse(ARTICLE).unwrap(),
        );
        let (preview, updated) = cache.access(&|| true, |store| {
            assert!(store.publish_local_link(&Published { document: document.clone(), source: None })?.is_some());
            assert!(store.save_local_link_preview(&document.id, VIDEO, &parsed)?.is_none());
            let preview = store.save_local_link_preview(&document.id, ARTICLE, &parsed)?.unwrap();
            assert_eq!(preview.title, "Field guide overview");
            assert!(store.read_source(&document.id)?.is_none());
            assert!(store.local_link_jobs()?.is_empty());
            let updated = store.update_local_title(&document.id, preview.updated_at, "New title")?;
            assert_eq!(store.save_local_link_preview(&document.id, ARTICLE, &parsed)?.unwrap().title, "New title");
            Ok((preview, updated))
        }).unwrap().unwrap();
        assert_eq!(updated.thumbnail_url.as_deref(), Some(artwork));

        let mut state = State::default();
        state.library.insert_document(document.clone());
        state.local_link_artwork_received(Some(preview));
        let mut older_acknowledgement = updated;
        older_acknowledgement.thumbnail_url = None;
        assert!(state.library.update_document(older_acknowledgement));
        let displayed = state.library.document(&document.id).unwrap();
        assert_eq!(displayed.title, "New title");
        assert_eq!(displayed.thumbnail_url.as_deref(), Some(artwork));
    }

    const MARKED: &str = "https://marked.dev/explore?q=select";

    #[test]
    #[ignore = "downloads the public Marked.dev preview into SAVIT_LINK_PREVIEW_QA"]
    fn save_live_marked_link_for_offline_reopen() {
        let root = std::env::var_os("SAVIT_LINK_PREVIEW_QA").unwrap();
        let cache = Cache::local_at(root.into());
        let mut state = open(&cache, |_| panic!("Saving a link must not extract an article"));
        let mut tx = Tx::default();
        assert!(state.queue_local_link(MARKED.into(), crate::store::LOCAL_WORKSPACE_ID.into(), LinkAction::Save, &mut tx));
        wait(&mut state, |state| state.library.documents.len() == 1);
        let id = state.library.documents[0].id.clone();
        state.open_gallery_document(id.clone(), &mut tx);
        state.request_reader_images();
        wait(&mut state, |state| {
            let doc = state.library.document(&id).unwrap();
            doc.link_description.is_some() && doc.thumbnail_url.as_deref()
                .is_some_and(|url| crate::assets::read(&cache, url, &|| true).is_some())
        });
    }

    #[test]
    #[ignore = "reopens the saved Marked.dev preview from SAVIT_LINK_PREVIEW_QA"]
    fn reopen_live_marked_link_and_cover_offline() {
        let root = std::env::var_os("SAVIT_LINK_PREVIEW_QA").unwrap();
        let cache = Cache::local_at(root.into());
        let mut state = open(&cache, |_| panic!("A saved link should reopen without a provider"));
        let doc = state.library.documents[0].clone();
        assert_eq!(doc.source_url.as_deref(), Some(MARKED));
        assert!(doc.is_saved_link() && state.can_open_original(&doc.id));
        assert!(doc.title.contains("marked.dev") && doc.title != "marked.dev");
        assert!(doc.link_description.as_ref().is_some_and(|text| !text.is_empty()));
        let url = doc.thumbnail_url.unwrap();
        state.open_gallery_document(doc.id, &mut Tx::default());
        state.request_reader_images();
        wait(&mut state, |state| state.image_snapshot(&url).phase == crate::image_store::Phase::Ready);
    }

    #[test]
    #[ignore = "calls public Repruv"]
    fn local_repruv_live_smoke() {
        let directory = tempfile::tempdir().unwrap();
        let cache = Cache::local_at(directory.path().to_owned());
        let mut state = paste(
            open(&cache, providers::fetch),
            "https://en.wikipedia.org/wiki/Markdown",
        );
        wait(&mut state, |s| {
            s.library.documents.iter().any(|doc| !doc.is_saved_link())
                || s.local_links.jobs.iter().any(|job| job.error.is_some())
        });
        assert_eq!(
            state.library.documents.len(),
            1,
            "{:?}",
            state
                .local_links
                .jobs
                .first()
                .and_then(|job| job.error.as_deref())
        );
        let document = &state.library.documents[0];
        assert!(document.title.contains("Markdown"));
        assert!(
            cache
                .access(&|| true, |store| store.read_source(&document.id))
                .unwrap()
                .flatten()
                .is_some_and(|body| body.len() > 1000)
        );
    }
}
