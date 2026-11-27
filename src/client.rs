use reqwest::blocking::{Client, Response};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use std::io::Read;
use std::sync::OnceLock;
use std::time::Duration;


#[derive(Clone, Serialize, Deserialize)]
pub struct Session {
    pub access_token: String,
    pub api_base_url: String,
    pub user: User,
}

#[derive(Clone, Default, Serialize, Deserialize)]
pub struct User {
    #[serde(default)]
    pub id: Option<String>,
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub email: Option<String>,
}

#[derive(Clone, Default, Serialize, Deserialize)]
pub struct Document {
    #[serde(rename = "trashedAt", default)]
    pub trashed_at: Option<i64>,
    #[serde(default)]
    pub tags: Vec<String>,
    #[serde(alias = "_id")]
    pub id: String,
    pub title: String,
    #[serde(alias = "type", default)]
    pub kind: String,
    #[serde(rename = "sourceUrl", default)]
    pub source_url: Option<String>,
    #[serde(rename = "linkDescription", default, skip_serializing_if = "Option::is_none")]
    pub link_description: Option<String>,
    #[serde(rename = "sourceKind", default)]
    pub source_kind: Option<String>,
    #[serde(rename = "thumbnailUrl", default)]
    pub thumbnail_url: Option<String>,
    #[serde(rename = "coverSourceUrl", default)]
    pub cover_source_url: Option<String>,
    #[serde(rename = "xContent", default)]
    pub x_content: Option<XContent>,
    #[serde(rename = "createdAt", default, deserialize_with = "milliseconds")]
    pub created_at: i64,
    #[serde(rename = "updatedAt", default, deserialize_with = "milliseconds")]
    pub updated_at: i64,
    #[serde(rename = "sourceKey", default)]
    pub source_key: String,
    #[serde(rename = "sidecarRevision", default)]
    pub sidecar_revision: String,
    #[serde(rename = "workspaceId", default)]
    pub workspace_id: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct XContent {
    pub kind: XKind,
    pub author: Option<String>,
    pub handle: Option<String>,
    pub post_count: Option<usize>,
    pub first_post_end: Option<usize>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub partial: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum XKind {
    Article,
    Tweet,
    Thread,
}

impl Document {
    pub(crate) fn document_type(&self) -> crate::document_type::DocumentType {
        crate::document_type::DocumentType::resolve(self)
    }

    pub(crate) fn is_saved_link(&self) -> bool {
        self.source_key.starts_with("document:saved-link:")
    }

    pub(crate) fn is_transcript(&self) -> bool {
        self.document_type().has_transcript_view()
    }

    pub(crate) fn x_kind(&self) -> Option<XKind> {
        self.document_type().kind.x_kind()
    }

    pub(crate) fn x_handle(&self) -> Option<String> {
        if let Some(handle) = self.x_content.as_ref().and_then(|content| content.handle.as_ref()) {
            return Some(handle.clone());
        }
        let url = crate::document_type::x_permalink(self)?;
        let handle = url.path_segments()?.next()?;
        if handle == "i" || handle.is_empty() || handle.len() > 15
            || !handle.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'_')
        {
            return self.title.strip_prefix("Tweet from @")
                .filter(|value| !value.is_empty() && *value != "Unknown")
                .map(str::to_owned);
        }
        Some(handle.to_owned())
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Workspace {
    pub id: String,
    pub name: String,
    #[serde(rename = "isDefault", default)]
    pub is_default: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub icon: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color: Option<String>,
}

#[derive(Deserialize)]
pub struct ManifestPage {
    #[serde(rename = "userId")]
    pub user_id: String,
    pub documents: Vec<Document>,
    #[serde(default)]
    pub workspaces: Option<Vec<Workspace>>,
    #[serde(default)]
    pub collections: Option<Vec<crate::collections::Collection>>,
    #[serde(rename = "isDone")]
    pub is_done: bool,
    pub cursor: Option<String>,
}

#[derive(Deserialize)]
pub struct Source {
    pub id: String,
    #[serde(rename = "sourceKey")]
    pub source_key: String,
    pub content: Option<String>,
    pub ready: bool,
    #[serde(rename = "previewOnly", default)]
    pub preview_only: bool,
    #[serde(rename = "xPreview", default)]
    pub x_preview: Option<crate::x_bookmark_reader::Post>,
}
#[derive(Deserialize)]
pub struct Sources {
    #[serde(rename = "userId")]
    pub user_id: String,
    pub sources: Vec<Source>,
}
#[derive(Deserialize)]
pub struct Presence {
    #[serde(rename = "userId")]
    pub user_id: String,
    #[serde(rename = "presentIds")]
    pub present_ids: Vec<String>,
}

#[derive(Deserialize)]
pub struct SavedLink {
    #[serde(rename = "userId")]
    pub user_id: String,
    pub document: Document,
    #[serde(rename = "coverPending", default)]
    pub cover_pending: bool,
}

#[derive(Clone, Deserialize)]
pub struct LinkStatus {
    #[serde(rename = "userId")]
    pub user_id: String,
    pub document: Document,
    pub stage: String,
    pub error: Option<String>,
}

#[derive(Deserialize)]
pub struct LinkStatusResponse {
    #[serde(flatten)]
    pub status: LinkStatus,
    #[serde(rename = "coverPending", default)]
    pub cover_pending: bool,
}

// Legacy imports sometimes copied Convex's fractional _creationTime. Normalize
// at the JSON boundary; one old timestamp must not reject an entire page.
pub(crate) fn milliseconds<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> Result<i64, D::Error> {
    let value = f64::deserialize(deserializer)?;
    if !value.is_finite() || value < 0.0 || value >= i64::MAX as f64 {
        return Err(serde::de::Error::custom("Invalid document timestamp"));
    }
    Ok(value.trunc() as i64)
}

#[derive(Debug)]
pub enum ApiError {
    Unauthorized,
    Pending,
    SlowDown,
    Denied,
    Expired,
    Network,
    Other(String),
}

impl ApiError {
    pub fn message(&self) -> String {
        match self {
            Self::Unauthorized => {
                "This device is disconnected or its session expired. Sign in again.".into()
            }
            Self::Denied => "Pairing was cancelled in the browser.".into(),
            Self::Expired => "This pairing code expired. Start sign-in again.".into(),
            Self::Network => "You’re offline. Your saved library is still available.".into(),
            Self::Other(message) => message.clone(),
            _ => "Could not connect to Savit. Please try again.".into(),
        }
    }
}

pub fn client() -> Result<Client, ApiError> {
    static HTTP: OnceLock<Client> = OnceLock::new();
    if let Some(client) = HTTP.get() {
        return Ok(client.clone());
    }
    let client = Client::builder()
        .timeout(Duration::from_secs(25))
        .connect_timeout(Duration::from_secs(8))
        .redirect(reqwest::redirect::Policy::none())
        .user_agent("SavitDesktop/0.1 Rune")
        .build()
        .map_err(|_| ApiError::Other("Could not start the network client.".into()))?;
    let _ = HTTP.set(client);
    Ok(HTTP.get().expect("HTTP client initialized").clone())
}

pub(crate) fn cloud_client() -> Result<Client, ApiError> {
    Err(ApiError::Other("Savit Cloud is unavailable in Savit Offline.".into()))
}

pub fn validate_session(session: &Session) -> Result<(), ApiError> {
    let url = reqwest::Url::parse(&session.api_base_url)
        .map_err(|_| ApiError::Other("Invalid API address.".into()))?;
    if url.scheme() != "https"
        || !url.host_str().unwrap_or_default().ends_with(".convex.site")
        || url.path() != "/"
        || url.query().is_some()
        || !url.username().is_empty()
        || url.password().is_some()
    {
        return Err(ApiError::Other(
            "Savit returned an unexpected API address.".into(),
        ));
    }
    let key = session.access_token.strip_prefix("sd_").unwrap_or_default();
    if key.len() != 64 || !key.bytes().all(|c| c.is_ascii_hexdigit()) {
        return Err(ApiError::Unauthorized);
    }
    Ok(())
}

pub(crate) fn decode<T: DeserializeOwned>(response: Response) -> Result<T, ApiError> {
    if response.status().as_u16() == 401 {
        return Err(ApiError::Unauthorized);
    }
    if !response.status().is_success() {
        let status = response.status().as_u16();
        let error = response
            .json::<serde_json::Value>()
            .ok()
            .and_then(|b| b["error"].as_str().map(str::to_owned))
            .unwrap_or_default();
        return Err(match error.as_str() {
            "authorization_pending" => ApiError::Pending,
            "slow_down" => ApiError::SlowDown,
            "access_denied" => ApiError::Denied,
            "expired_token" => ApiError::Expired,
            _ if matches!(status, 400 | 403 | 404 | 409 | 429)
                && !error.is_empty()
                && error.len() <= 1200 =>
            {
                ApiError::Other(error)
            }
            _ => ApiError::Other("Savit is unavailable. Please try again.".into()),
        });
    }
    const MAX_RESPONSE: usize = 16 * 1024 * 1024;
    if response
        .content_length()
        .is_some_and(|size| size > MAX_RESPONSE as u64)
    {
        return Err(ApiError::Other(
            "Savit returned an oversized response.".into(),
        ));
    }
    let mut bytes = Vec::new();
    response
        .take(MAX_RESPONSE as u64 + 1)
        .read_to_end(&mut bytes)
        .map_err(network_io_error)?;
    if bytes.len() > MAX_RESPONSE {
        return Err(ApiError::Other(
            "Savit returned an oversized response.".into(),
        ));
    }
    serde_json::from_slice(&bytes)
        .map_err(|_| ApiError::Other("Savit returned an unexpected response.".into()))
}

fn network_io_error(_: std::io::Error) -> ApiError {
    ApiError::Network
}

fn network_error(_: reqwest::Error) -> ApiError {
    ApiError::Network
}

pub fn manifest(session: &Session, cursor: Option<&str>) -> Result<ManifestPage, ApiError> {
    validate_session(session)?;
    let mut request = cloud_client()?
        .get(format!("{}/api/v1/desktop/manifest", session.api_base_url))
        .bearer_auth(&session.access_token);
    if let Some(cursor) = cursor {
        request = request.query(&[("cursor", cursor)]);
    }
    decode(request.send().map_err(network_error)?)
}

pub fn sources(session: &Session, ids: &[String]) -> Result<Sources, ApiError> {
    source_batch(session, ids, false)
}

pub(crate) fn x_previews(session: &Session, ids: &[String]) -> Result<Sources, ApiError> {
    source_batch(session, ids, true)
}

fn source_batch(session: &Session, ids: &[String], x_previews: bool) -> Result<Sources, ApiError> {
    validate_session(session)?;
    let body = if x_previews {
        serde_json::json!({"documentIds": ids, "xPreviews": true})
    } else {
        serde_json::json!({"documentIds": ids})
    };
    decode(
        cloud_client()?
            .post(format!("{}/api/v1/desktop/sources", session.api_base_url))
            .bearer_auth(&session.access_token)
            .json(&body)
            .send()
            .map_err(network_error)?,
    )
}

pub fn presence(session: &Session, ids: &[String]) -> Result<Presence, ApiError> {
    validate_session(session)?;
    decode(
        cloud_client()?
            .post(format!("{}/api/v1/desktop/presence", session.api_base_url))
            .bearer_auth(&session.access_token)
            .json(&serde_json::json!({"documentIds": ids}))
            .send()
            .map_err(network_error)?,
    )
}

pub fn save_link(
    session: &Session,
    url: &str,
    workspace: &str,
    request_id: &str,
    action: crate::capture::LinkAction,
) -> Result<SavedLink, ApiError> {
    validate_session(session)?;
    let path = match action {
        crate::capture::LinkAction::Save => "saved-links",
        crate::capture::LinkAction::Import => "links",
    };
    let response = cloud_client()?
        .post(format!("{}/api/v1/desktop/{path}", session.api_base_url))
        .bearer_auth(&session.access_token)
        .json(&serde_json::json!({"url": url, "workspaceId": workspace, "requestId": request_id}))
        .send()
        .map_err(network_error)?;
    if action == crate::capture::LinkAction::Save && response.status().as_u16() == 404 {
        return Err(ApiError::Other(
            "Saving a link without importing its content requires an updated Savit server.".into(),
        ));
    }
    decode(response)
}

#[derive(Deserialize)]
pub(crate) struct TagCatalog {
    #[serde(rename = "userId")]
    pub user_id: String,
    #[serde(rename = "workspaceId")]
    pub workspace_id: String,
    pub tags: Vec<String>,
}
pub(crate) fn document_tags(session: &Session, id: &str) -> Result<TagCatalog, ApiError> {
    validate_session(session)?;
    decode(
        cloud_client()?
            .get(format!("{}/api/v1/desktop/tags", session.api_base_url))
            .bearer_auth(&session.access_token)
            .query(&[("documentId", id)])
            .send()
            .map_err(network_error)?,
    )
}

pub(crate) fn organization_catalog(
    session: &Session,
) -> Result<crate::organization::Catalog, ApiError> {
    validate_session(session)?;
    decode(
        cloud_client()?
            .get(format!(
                "{}/api/v1/desktop/organization",
                session.api_base_url
            ))
            .bearer_auth(&session.access_token)
            .send()
            .map_err(network_error)?,
    )
}
pub(crate) fn write_organization(
    session: &Session,
    operation: &crate::organization::Operation,
) -> Result<crate::organization::Written, ApiError> {
    validate_session(session)?;
    decode(
        cloud_client()?
            .post(format!(
                "{}/api/v1/desktop/organization",
                session.api_base_url
            ))
            .bearer_auth(&session.access_token)
            .json(&serde_json::json!({"operation":operation}))
            .send()
            .map_err(network_error)?,
    )
}

pub fn update_document(
    session: &Session,
    id: &str,
    updated_at: i64,
    change: &crate::info::Change,
) -> Result<SavedLink, ApiError> {
    validate_session(session)?;
    decode(cloud_client()?.post(format!("{}/api/v1/desktop/document", session.api_base_url))
        .bearer_auth(&session.access_token)
        .json(&serde_json::json!({"documentId": id, "expectedUpdatedAt": updated_at, "change": change}))
        .send().map_err(network_error)?)
}

pub(crate) fn trash_document(
    session: &Session,
    id: &str,
    updated_at: i64,
) -> Result<SavedLink, ApiError> {
    validate_session(session)?;
    decode(
        cloud_client()?
            .delete(format!("{}/api/v1/desktop/document", session.api_base_url))
            .bearer_auth(&session.access_token)
            .json(&serde_json::json!({"documentId":id,"expectedUpdatedAt":updated_at}))
            .send()
            .map_err(network_error)?,
    )
}

pub(crate) fn restore_document(
    session: &Session,
    id: &str,
    updated_at: i64,
) -> Result<SavedLink, ApiError> {
    validate_session(session)?;
    decode(
        cloud_client()?
            .post(format!(
                "{}/api/v1/desktop/document/restore",
                session.api_base_url
            ))
            .bearer_auth(&session.access_token)
            .json(&serde_json::json!({"documentId":id,"expectedUpdatedAt":updated_at}))
            .send()
            .map_err(network_error)?,
    )
}

pub fn link_status(session: &Session, id: &str) -> Result<LinkStatusResponse, ApiError> {
    validate_session(session)?;
    decode(
        cloud_client()?
            .get(format!(
                "{}/api/v1/desktop/link-status",
                session.api_base_url
            ))
            .bearer_auth(&session.access_token)
            .query(&[("documentId", id)])
            .send()
            .map_err(network_error)?,
    )
}

pub(crate) fn retry_article(session: &Session, id: &str) -> Result<(), ApiError> {
    validate_session(session)?;
    let _: serde_json::Value = decode(cloud_client()?
        .post(format!("{}/api/v1/desktop/link-retry", session.api_base_url))
        .bearer_auth(&session.access_token)
        .json(&serde_json::json!({"documentId": id}))
        .send().map_err(network_error)?)?;
    Ok(())
}

pub fn open_link(url: &str) {
    if let Ok(parsed) = reqwest::Url::parse(url)
        && matches!(parsed.scheme(), "https" | "http")
    {
        let _ = webbrowser::open(url);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn legacy_fractional_timestamps_do_not_reject_a_manifest_page() {
        let document: Document = serde_json::from_str(r#"{"id":"doc","title":"Title","kind":"text_document","createdAt":1783892991959.1135,"updatedAt":1786154314118,"sourceKey":"v1"}"#).unwrap();
        assert_eq!(document.created_at, 1783892991959);
        assert_eq!(document.updated_at, 1786154314118);
    }
    #[test]
    fn standalone_keeps_provider_http_and_has_no_cloud_transport() {
        assert!(client().is_ok());
        assert!(cloud_client().is_err());
    }
    #[test]
    fn credentials_cannot_be_sent_to_an_untrusted_api_host() {
        let mut session = Session {
            access_token: format!("sd_{}", "a".repeat(64)),
            api_base_url: "https://test.convex.site".into(),
            user: User::default(),
        };
        assert!(validate_session(&session).is_ok());
        session.api_base_url = "https://test.convex.site.evil.com".into();
        assert!(validate_session(&session).is_err());
        session.api_base_url = "https://test.convex.site@evil.com".into();
        assert!(validate_session(&session).is_err());
    }
}

/// Published derivatives are fetched independently from immutable source bodies.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct AiDocument {
    pub id: String,
    pub source_key: String,
    pub summary: Option<String>,
    #[serde(default)]
    pub summary_status: String,
    #[serde(default)]
    pub summary_revision: String,
    pub summary_result_id: Option<String>,
    pub summary_requested_at: Option<f64>,
    pub summary_error: Option<String>,
    #[serde(default)]
    pub can_summarize: bool,
    #[serde(default)]
    pub has_notes: bool,
    #[serde(default)]
    pub can_clean: bool,
    #[serde(default)]
    pub cleaning_status: String,
    pub cleaning_error: Option<String>,
    pub cleaned_transcript: Option<String>,
    pub has_cleaned_transcript: Option<bool>,
    pub cleaned_transcript_included: Option<bool>,
    pub cleaned_revision: Option<u64>,
    pub format: Option<String>,
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AiDocuments {
    pub user_id: String,
    pub documents: Vec<AiDocument>,
}
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AiMutationResult {
    pub status: Option<String>,
    pub cancelled: Option<bool>,
    pub retry_after_ms: Option<u64>,
}
pub fn ai_read(
    session: &Session,
    document_id: &str,
    include_cleaned: bool,
) -> Result<AiDocuments, ApiError> {
    validate_session(session)?;
    decode(
        cloud_client()?
            .post(format!("{}/api/v1/desktop/ai", session.api_base_url))
            .bearer_auth(&session.access_token)
            .json(&serde_json::json!({"documentIds":[document_id], "includeCleanedTranscript":include_cleaned}))
            .send()
            .map_err(network_error)?,
    )
}
pub fn ai_mutate(
    session: &Session,
    operation: crate::ai::Operation,
    document_id: &str,
    format: crate::ai::SummaryFormat,
    include_notes: bool,
) -> Result<AiMutationResult, ApiError> {
    validate_session(session)?;
    let payload = if operation == crate::ai::Operation::Summary {
        serde_json::json!({"documentId":document_id,"format":format,"includeNotes":include_notes})
    } else {
        serde_json::json!({"documentId":document_id})
    };
    let response = cloud_client()?
        .post(format!(
            "{}/api/v1/desktop/ai/{}",
            session.api_base_url,
            operation.path()
        ))
        .bearer_auth(&session.access_token)
        .json(&payload)
        .send()
        .map_err(network_error)?;
    if operation == crate::ai::Operation::Summary && response.status().as_u16() == 429 {
        let result: AiMutationResult = response.json().map_err(network_error)?;
        if result.status.as_deref() == Some("cooldown") {
            return Ok(result);
        }
        return Err(ApiError::Other(
            "Summary requests are temporarily limited. Try again shortly.".into(),
        ));
    }
    decode(response)
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct AnnotationAnchor {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub recording_section: Option<RecordingSectionAnchor>,
    pub block_id: String,
    pub order: usize,
    pub start: usize,
    pub end: usize,
    pub exact: String,
    pub quote: String,
    pub prefix: String,
    pub suffix: String,
}
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct RecordingSectionAnchor {
    pub section_id: String,
    pub start_ms: u64,
    pub end_ms: u64,
}
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct AnnotationNote {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub media_time_ms: Option<u64>,
    pub id: String,
    pub client_id: String,
    pub text: String,
    pub revision: u64,
    pub created_at: f64,
    pub updated_at: f64,
}
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Annotation {
    pub id: String,
    pub client_id: String,
    pub source_key: String,
    pub source_hash: String,
    pub anchor: AnnotationAnchor,
    pub color: String,
    pub revision: u64,
    pub created_at: f64,
    pub updated_at: f64,
    pub notes: Vec<AnnotationNote>,
}
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Annotations {
    pub user_id: String,
    pub document_id: String,
    pub source_key: String,
    pub source_hash: String,
    pub source_ready: bool,
    pub revision: String,
    pub annotations: Vec<Annotation>,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Sidecar {
    pub id: String,
    pub source_key: String,
    pub revision: String,
    pub ai: AiDocument,
    pub annotations: Annotations,
    pub notes_text: String,
    pub notes_html: Option<String>,
    pub original: Option<OriginalFile>,
    #[serde(default)]
    pub book_outline: Vec<BookSection>,
    pub book_cover_start: Option<usize>,
    #[serde(default)]
    pub(crate) pdf_reading: Option<crate::pdf_import::Metadata>,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub(crate) struct BookSection {
    pub title: String,
    pub start: usize,
    pub page: usize,
    pub outline: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct OriginalFile {
    pub document_id: String,
    pub id: String,
    pub version: String,
    pub file_name: String,
    pub mime_type: String,
    pub size: Option<u64>,
    pub sha256: Option<String>,
}
#[derive(Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OriginalTicket {
    pub user_id: String,
    pub file: OriginalFile,
    pub url: String,
    pub expires_at: u64,
}
pub fn original_ticket(session: &Session, file: &OriginalFile) -> Result<OriginalTicket, ApiError> {
    request_original_ticket(session, &file.document_id, &file.version, false)
}

pub(crate) fn original_pdf_preview(session: &Session, file: &OriginalFile) -> Result<OriginalTicket, ApiError> {
    request_original_ticket(session, &file.document_id, &file.version, true)
}

pub(crate) fn book_cover_url(session: &Session, id: &str, key: &str) -> Result<Option<String>, ApiError> {
    #[derive(Deserialize)]
    struct Ticket {
        url: Option<String>,
    }
    validate_session(session)?;
    let ticket: Ticket = decode(
        cloud_client()?.post(format!("{}/api/v1/desktop/book-cover", session.api_base_url))
            .bearer_auth(&session.access_token)
            .json(&serde_json::json!({ "documentId": id, "sourceKey": key }))
            .send().map_err(network_error)?,
    )?;
    Ok(ticket.url.filter(|value| {
        reqwest::Url::parse(value).is_ok_and(|url| {
            url.scheme() == "https" && url.host_str().is_some_and(|host| host.ends_with(".r2.cloudflarestorage.com"))
                && url.username().is_empty() && url.password().is_none()
        })
    }))
}

pub(crate) fn request_original_ticket(
    session: &Session, document_id: &str, version: &str, inline_pdf: bool,
) -> Result<OriginalTicket, ApiError> {
    validate_session(session)?;
    decode(
        cloud_client()?
            .post(format!("{}/api/v1/desktop/original", session.api_base_url))
            .bearer_auth(&session.access_token)
            .json(&serde_json::json!({
                "documentId": document_id, "version": version, "inlinePdf": inline_pdf,
            }))
            .send()
            .map_err(network_error)?,
    )
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Sidecars {
    pub user_id: String,
    pub documents: Vec<Sidecar>,
}
pub fn sidecars(session: &Session, ids: &[String]) -> Result<Sidecars, ApiError> {
    validate_session(session)?;
    let result = decode(
        cloud_client()?
            .post(format!("{}/api/v1/desktop/sidecars", session.api_base_url))
            .bearer_auth(&session.access_token)
            .json(&serde_json::json!({"documentIds":ids}))
            .send()
            .map_err(network_error)?,
    );
    // Very large bounded note sets may not fit together in one Convex result.
    if matches!(result, Err(ApiError::Other(_))) && ids.len() > 1 {
        let mut documents = Vec::new();
        let mut user_id = None;
        for id in ids {
            let value = sidecars(session, std::slice::from_ref(id))?;
            if user_id.as_ref().is_some_and(|user| user != &value.user_id) {
                return Err(ApiError::Unauthorized);
            }
            user_id = Some(value.user_id);
            documents.extend(value.documents);
        }
        return Ok(Sidecars {
            user_id: user_id.unwrap_or_default(),
            documents,
        });
    }
    result
}
#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AnnotationWrite {
    #[serde(default)]
    pub previous_annotation: Option<Annotation>,
    pub user_id: String,
    pub document_id: String,
    pub annotation: Option<Annotation>,
    pub deleted_id: Option<String>,
}
pub fn annotations_read(session: &Session, document_id: &str) -> Result<Annotations, ApiError> {
    validate_session(session)?;
    decode(
        cloud_client()?
            .post(format!(
                "{}/api/v1/desktop/annotations",
                session.api_base_url
            ))
            .bearer_auth(&session.access_token)
            .json(&serde_json::json!({"documentId":document_id}))
            .send()
            .map_err(network_error)?,
    )
}
pub fn annotation_write(
    session: &Session,
    path: &str,
    body: &serde_json::Value,
) -> Result<AnnotationWrite, ApiError> {
    validate_session(session)?;
    decode(
        cloud_client()?
            .post(format!(
                "{}/api/v1/desktop/annotations/{path}",
                session.api_base_url
            ))
            .bearer_auth(&session.access_token)
            .json(body)
            .send()
            .map_err(network_error)?,
    )
}
