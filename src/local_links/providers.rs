use super::{Job, is_youtube, youtube};
use crate::client;
use reqwest::{StatusCode, Url, blocking::RequestBuilder};
use serde::Deserialize;
use serde_json::Value;
use std::io::Read;

pub(super) const MAX_SOURCE: usize = 768 * 1024;
const MAX_RESPONSE: usize = 3 * MAX_SOURCE;

pub(super) enum Outcome {
    Ready(Content),
    Pending(String),
}

pub(super) struct Content {
    pub title: String,
    pub text: String,
    pub cover: Option<String>,
    pub x_content: Option<client::XContent>,
}

pub(super) struct Failure {
    pub message: String,
    pub job_ended: bool,
}

impl Failure {
    pub(super) fn new(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
            job_ended: false,
        }
    }

    pub(super) fn ended(message: &str) -> Self {
        Self {
            message: message.into(),
            job_ended: true,
        }
    }
}

pub(super) fn fetch(job: &Job) -> Result<Outcome, Failure> {
    let http = client::client().map_err(|error| Failure::new(error.message()))?;
    let mut source = Url::parse(&job.url).map_err(|_| Failure::new("The saved URL is invalid."))?;
    source.set_fragment(None);
    if is_youtube(&job.url) {
        return youtube::fetch(&http, &source, job.remote_job.as_deref());
    }
    let (status, json) = get(
        http.get("https://repruv.com/api/extract")
            .query(&[("url", source.as_str())]),
        "Repruv",
    )?;
    article(status, json, &job.url)
}

pub(super) fn get(request: RequestBuilder, provider: &str) -> Result<(StatusCode, Value), Failure> {
    let response = request
        .header("Accept", "application/json")
        .send()
        .map_err(|_| {
            Failure::new(format!(
                "Couldn’t reach {provider}. Check your connection and retry."
            ))
        })?;
    let status = response.status();
    // Provider error responses are only used for known codes and never displayed verbatim.
    let mut bytes = Vec::new();
    response
        .take(MAX_RESPONSE as u64 + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| Failure::new(format!("Couldn’t read the response from {provider}.")))?;
    if bytes.len() > MAX_RESPONSE {
        return Err(Failure::new(
            "The provider response is too large to import.",
        ));
    }
    let data = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
    Ok((status, data))
}

pub(super) fn title(value: Option<&str>, fallback: &str) -> String {
    value
        .map(str::trim)
        .filter(|value| !value.is_empty() && !value.contains('\0'))
        .unwrap_or(fallback)
        .chars()
        .take(500)
        .collect()
}

pub(super) fn cover(value: Option<&str>) -> Option<String> {
    let normalized = crate::capture::normalized_url(value?).ok()?;
    normalized.starts_with("https://").then_some(normalized)
}

fn content(value: Option<&str>, provider: &str) -> Result<String, Failure> {
    let value = value.unwrap_or_default().trim();
    if value.is_empty() || value.len() > MAX_SOURCE || value.contains('\0') {
        return Err(Failure::new(format!(
            "{provider} didn’t return readable content within the import limit."
        )));
    }
    Ok(value.into())
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Article {
    markdown: String,
    title: Option<String>,
    cover_image: Option<String>,
    #[serde(default)]
    x_content: Value,
    content_status: Option<String>,
}

pub(super) fn article(status: StatusCode, data: Value, url: &str) -> Result<Outcome, Failure> {
    if status == StatusCode::TOO_MANY_REQUESTS {
        return Err(Failure::new(
            "Repruv is rate limited. Try again in a minute.",
        ));
    }
    if !status.is_success() {
        return Err(Failure::new(
            "Repruv couldn’t extract this link. You can still save the link.",
        ));
    }
    let article: Article = serde_json::from_value(data)
        .map_err(|_| Failure::new("Repruv didn’t return an article."))?;
    if article.content_status.as_deref() == Some("preview") {
        return Err(Failure::new(
            "Repruv returned an article preview. Open the original to read the full article.",
        ));
    }
    let text = content(Some(article.markdown.trim_end()), "Repruv")?;
    let mut x_content: Option<client::XContent> = serde_json::from_value(article.x_content).ok();
    if let Some(value) = &x_content
        && value.kind == client::XKind::Thread
        && !value.first_post_end.is_some_and(|end| {
            text.get(end..)
                .is_some_and(|tail| tail.starts_with("\n\n---\n\n"))
        })
    {
        x_content = None;
    }
    let fallback = crate::ui::http_host(url).unwrap_or_else(|| "Article".into());
    Ok(Outcome::Ready(Content {
        title: title(article.title.as_deref(), &fallback),
        text,
        cover: cover(article.cover_image.as_deref()),
        x_content,
    }))
}
