//! YouTube link import. The desktop link queue owns persistence and retries.
use super::providers::{Content, Failure, MAX_SOURCE, Outcome, cover, get, title};
use crate::processing_keys::ProcessingKey;
use reqwest::{StatusCode, Url, blocking::Client, header::HeaderValue};
use serde::Serialize;
use serde_json::Value;
use std::time::Duration;

const VERSION: u8 = 1;
const SUPADATA_TRANSCRIPT: &str = "https://api.supadata.ai/v1/transcript";

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct TranscriptResult {
    format_version: u8,
    #[serde(flatten)]
    outcome: TranscriptOutcome,
}

#[derive(Serialize)]
#[serde(
    tag = "status",
    rename_all = "snake_case",
    rename_all_fields = "camelCase"
)]
enum TranscriptOutcome {
    Ready { text: String },
    Pending { job_id: String },
    Failed { code: FailureCode },
}

#[derive(Serialize)]
#[serde(rename_all = "snake_case")]
enum FailureCode {
    InvalidKey,
    RateLimited,
    JobExpired,
    JobFailed,
    InvalidJob,
    ProviderError,
    InvalidResponse,
    EmptyTranscript,
}

fn valid_job_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 128
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
}

fn trim_text(text: &str) -> &str {
    // Match JavaScript trimming for the cross-runtime source text.
    text.trim_matches(|c: char| c == '\u{feff}' || (c.is_whitespace() && c != '\u{0085}'))
}

fn segment_text(value: &Value) -> Option<&str> {
    value["text"]
        .as_str()
        .map(trim_text)
        .filter(|text| !text.is_empty())
        .or_else(|| {
            value["content"]
                .as_str()
                .map(trim_text)
                .filter(|text| !text.is_empty())
        })
}

fn normalized_text(payload: &Value) -> String {
    let value = if payload.is_object() && segment_text(payload).is_none() {
        &payload["content"]
    } else {
        payload
    };
    match value {
        Value::String(text) => trim_text(text).to_owned(),
        Value::Array(chunks) => chunks
            .iter()
            .filter_map(segment_text)
            .collect::<Vec<_>>()
            .join(" "),
        _ => segment_text(value).unwrap_or_default().to_owned(),
    }
}

fn response(status: StatusCode, body: &Value, job: Option<&str>) -> TranscriptResult {
    TranscriptResult {
        format_version: VERSION,
        outcome: normalize(status, body, job),
    }
}

fn normalize(status: StatusCode, body: &Value, job: Option<&str>) -> TranscriptOutcome {
    use TranscriptOutcome::*;
    let failed = |code| Failed { code };
    let pending = |id: &str| Pending {
        job_id: id.to_owned(),
    };

    match status {
        StatusCode::UNAUTHORIZED => return failed(FailureCode::InvalidKey),
        StatusCode::FORBIDDEN if body["error"] == "invalid-api-key" => {
            return failed(FailureCode::InvalidKey);
        }
        StatusCode::TOO_MANY_REQUESTS => return failed(FailureCode::RateLimited),
        StatusCode::NOT_FOUND if job.is_some() => return failed(FailureCode::JobExpired),
        StatusCode::ACCEPTED => {
            return match (job, body["jobId"].as_str()) {
                (Some(id), Some(reported)) if id != reported => {
                    failed(FailureCode::InvalidResponse)
                }
                (Some(id), _) => pending(id),
                (None, Some(id)) if valid_job_id(id) => pending(id),
                _ => failed(FailureCode::InvalidJob),
            };
        }
        _ if !status.is_success() => return failed(FailureCode::ProviderError),
        _ => {}
    }

    match (job, body["status"].as_str()) {
        (Some(id), Some("queued" | "active" | "pending" | "processing")) => return pending(id),
        (_, Some("failed" | "error")) => return failed(FailureCode::JobFailed),
        (_, Some(state)) if state != "completed" => return failed(FailureCode::InvalidResponse),
        _ => {}
    }
    // When polling, prefer the completed result over an earlier top-level preview.
    let completed = job.map(|_| &body["result"]["content"]);
    let text = completed
        .into_iter()
        .chain([&body["content"], &body["result"], &body["text"]])
        .find(|value| !value.is_null())
        .map(normalized_text)
        .unwrap_or_default();
    if text.contains('\0') {
        failed(FailureCode::InvalidResponse)
    } else if text.is_empty() {
        failed(FailureCode::EmptyTranscript)
    } else {
        Ready { text }
    }
}

fn failure(code: FailureCode) -> Failure {
    match code {
        FailureCode::InvalidKey => {
            Failure::new("Supadata rejected the API key. Update it in Settings.")
        }
        FailureCode::RateLimited => {
            Failure::new("Supadata is rate limited. Check your plan or retry later.")
        }
        FailureCode::JobExpired => {
            Failure::ended("The Supadata job expired. Retry to request a new transcript.")
        }
        FailureCode::JobFailed => Failure::ended("Supadata couldn’t finish the transcript."),
        FailureCode::InvalidJob => Failure::ended("Supadata didn’t return a valid job ID."),
        FailureCode::ProviderError => Failure::new(
            "Supadata couldn’t transcribe this video. Check that the video is public and your account has credits.",
        ),
        FailureCode::InvalidResponse => {
            Failure::new("Supadata returned an unreadable transcript response.")
        }
        FailureCode::EmptyTranscript => {
            Failure::new("Supadata didn’t find spoken content in this video.")
        }
    }
}

pub(super) fn transcript(
    status: StatusCode,
    body: &Value,
    job: Option<&str>,
) -> Result<Outcome, Failure> {
    match response(status, body, job).outcome {
        TranscriptOutcome::Ready { text } if text.len() > MAX_SOURCE => Err(Failure::new(
            "Supadata didn’t return readable content within the import limit.",
        )),
        TranscriptOutcome::Ready { text } => Ok(Outcome::Ready(Content {
            title: "YouTube transcript".into(),
            text,
            cover: None,
            x_content: None,
        })),
        TranscriptOutcome::Pending { job_id } => Ok(Outcome::Pending(job_id)),
        TranscriptOutcome::Failed { code } => Err(failure(code)),
    }
}

pub(super) fn fetch(http: &Client, source: &Url, job: Option<&str>) -> Result<Outcome, Failure> {
    let key = ProcessingKey::Supadata
        .read()
        .map_err(Failure::new)?
        .ok_or_else(|| {
            Failure::new("Add a Supadata API key in Settings, then retry this YouTube import.")
        })?;
    let mut token = HeaderValue::from_bytes(&key)
        .map_err(|_| Failure::new("Replace the Supadata API key in Settings."))?;
    token.set_sensitive(true);
    let request = if let Some(id) = job {
        if !valid_job_id(id) {
            return Err(Failure::ended("Supadata returned an invalid job ID."));
        }
        http.get(format!("{SUPADATA_TRANSCRIPT}/{id}"))
    } else {
        http.get(SUPADATA_TRANSCRIPT).query(&[
            ("url", source.as_str()),
            ("mode", "auto"),
            ("text", "true"),
        ])
    };
    let (status, body) = get(request.header("x-api-key", token), "Supadata")?;
    let mut result = transcript(status, &body, job)?;
    if let Outcome::Ready(content) = &mut result {
        let watch = crate::youtube::video_id_from_url(source.as_str())
            .map(|id| format!("https://www.youtube.com/watch?v={id}"));
        let request = http
            .get("https://www.youtube.com/oembed")
            .query(&[
                ("url", watch.as_deref().unwrap_or(source.as_str())),
                ("format", "json"),
            ])
            .timeout(Duration::from_secs(4));
        if let Ok((status, data)) = get(request, "YouTube")
            && status.is_success()
        {
            content.title = title(data["title"].as_str(), &content.title);
            content.cover = cover(data["thumbnail_url"].as_str());
        }
    }
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde::Deserialize;

    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct Case {
        name: String,
        http_status: u16,
        body: Value,
        job_id: Option<String>,
        expected: Value,
    }

    #[test]
    fn shared_supadata_responses_match_the_v1_contract() {
        let cases: Vec<Case> = serde_json::from_str(include_str!(
            "../../fixtures/imports/youtube-supadata-v1.json"
        ))
        .unwrap();
        let schema: Value = serde_json::from_str(include_str!(
            "../../contracts/imports/youtube-transcript-v1.schema.json"
        ))
        .unwrap();
        assert_eq!(schema["properties"]["formatVersion"]["const"], VERSION);
        for case in cases {
            let status = StatusCode::from_u16(case.http_status).unwrap();
            let result = response(status, &case.body, case.job_id.as_deref());
            assert_eq!(
                serde_json::to_value(result).unwrap(),
                case.expected,
                "{}",
                case.name
            );
        }
    }
}
