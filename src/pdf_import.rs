use crate::{ApiError, client, image_analysis, processing_keys::ProcessingKey};
use base64::{Engine, engine::general_purpose::STANDARD};
use pulldown_cmark::{Event, Parser, Tag};
use reqwest::blocking::RequestBuilder;
use serde::{Deserialize, Serialize};
use std::{io::Read, time::Duration};

const MAX_RESULT: usize = 8 * 1024 * 1024;
const MAX_RESPONSE: u64 = 3 * MAX_RESULT as u64;

const FORMAT_VERSION: u8 = 1;

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Metadata {
    format_version: u8,
    pub page_count: usize,
    pub page_starts: Vec<PageStart>,
    pub coverage: Coverage,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
pub(crate) struct PageStart {
    pub page: usize,
    pub start: usize,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Coverage {
    pub kind: CoverageKind,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
    pub pages_processed: usize,
    pub pages_ocr: usize,
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub(crate) enum CoverageKind {
    Complete,
    Partial,
    Unreadable,
}

#[derive(Serialize)]
pub(crate) struct Reading {
    pub text: String,
    #[serde(flatten)]
    pub metadata: Metadata,
    pub sections: Vec<crate::client::BookSection>,
}

impl Metadata {
    pub(crate) fn supported(&self) -> bool {
        self.format_version == FORMAT_VERSION
            && self.page_count > 0
            && self.coverage.pages_processed <= self.page_count
            && self.coverage.pages_ocr <= self.coverage.pages_processed
            && self
                .page_starts
                .first()
                .is_none_or(|first| first.start == 0)
            && self
                .page_starts
                .iter()
                .all(|entry| entry.page > 0 && entry.page <= self.page_count)
            && self
                .page_starts
                .windows(2)
                .all(|pair| pair[0].page < pair[1].page && pair[0].start < pair[1].start)
    }

    pub(crate) fn page_at(&self, text: &str, byte: usize) -> Option<usize> {
        let offset = text.get(..byte)?.encode_utf16().count();
        let index = self
            .page_starts
            .partition_point(|entry| entry.start <= offset)
            .checked_sub(1)?;
        Some(self.page_starts[index].page)
    }
}

pub(crate) fn extract(
    bytes: &[u8],
    active: impl Fn() -> bool,
) -> Result<Option<Reading>, ApiError> {
    let key = ProcessingKey::Mistral.read().map_err(ApiError::Other)?;
    if let Some(key) = key {
        let key = std::str::from_utf8(&key)
            .map_err(|_| ApiError::Other("Replace your Mistral API key in Settings.".into()))?;
        let (page_count, _) = image_analysis::read_pdf(bytes, true)?;
        if !active() {
            return Ok(None);
        }
        mistral(
            client::client()?.post("https://api.mistral.ai/v1/ocr"),
            key,
            bytes,
            page_count,
        )
        .map(Some)
    } else {
        let (page_count, pages) = image_analysis::read_pdf(bytes, false)?;
        assemble(page_count, pages).map(Some)
    }
}

fn mistral(
    request: RequestBuilder,
    key: &str,
    bytes: &[u8],
    page_count: usize,
) -> Result<Reading, ApiError> {
    // Send the selected PDF directly to the provider, without uploading it to storage first.
    let data_url = format!("data:application/pdf;base64,{}", STANDARD.encode(bytes));
    let failed = || {
        ApiError::Other("Couldn’t reach Mistral. Check your connection and retry this PDF.".into())
    };
    let response = request
        .bearer_auth(key)
        .timeout(Duration::from_secs(180))
        .json(&serde_json::json!({
            "model": "mistral-ocr-latest",
            "document": {"type": "document_url", "document_url": data_url},
            "include_image_base64": false
        }))
        .send()
        .map_err(|_| failed())?;
    let message = match response.status().as_u16() {
        200..=299 => None,
        401 | 403 => Some("Mistral rejected the API key. Update it in Settings and retry."),
        402 | 429 => Some("Mistral couldn’t process this PDF. Check your plan or try again later."),
        413 => Some("This PDF exceeds Mistral’s upload limit."),
        400 | 422 => Some(
            "Mistral couldn’t read this PDF. Check its size and page count, or remove the key in Settings to process it on this Mac.",
        ),
        _ => Some("Mistral couldn’t finish PDF processing. Try again."),
    };
    if let Some(message) = message {
        return Err(ApiError::Other(message.into()));
    }

    let mut body = Vec::new();
    response
        .take(MAX_RESPONSE + 1)
        .read_to_end(&mut body)
        .map_err(|_| failed())?;
    if body.len() as u64 > MAX_RESPONSE {
        return Err(too_large());
    }
    join_pages(&body, page_count)
}

fn join_pages(body: &[u8], page_count: usize) -> Result<Reading, ApiError> {
    #[derive(Deserialize)]
    struct Page {
        index: usize,
        markdown: String,
    }
    #[derive(Deserialize)]
    struct ResultPages {
        pages: Vec<Page>,
    }
    let result: ResultPages = serde_json::from_slice(body).map_err(|_| invalid_pages())?;
    assemble(
        page_count,
        result
            .pages
            .into_iter()
            .map(|page| image_analysis::PdfPage {
                index: page.index,
                text: page.markdown,
                ocr: true,
            })
            .collect(),
    )
}

fn invalid_pages() -> ApiError {
    ApiError::Other("The PDF service returned invalid page locations. Retry the import.".into())
}

fn assemble(
    page_count: usize,
    mut pages: Vec<image_analysis::PdfPage>,
) -> Result<Reading, ApiError> {
    pages.sort_unstable_by_key(|page| page.index);
    if page_count == 0
        || pages.last().is_some_and(|page| page.index >= page_count)
        || pages.windows(2).any(|pair| pair[0].index == pair[1].index)
    {
        return Err(invalid_pages());
    }

    let mut text = String::new();
    let mut page_starts = Vec::new();
    let mut utf16 = 0;
    let mut pages_ocr = 0;
    for page in pages {
        let cleaned = page.text.replace('\0', "");
        let page_text = without_image_embeds(&cleaned);
        if page_text.is_empty() {
            continue;
        }
        let separator = if text.is_empty() { "" } else { "\n\n" };
        if text.len() + separator.len() + page_text.len() > MAX_RESULT {
            return Err(too_large());
        }
        text.push_str(separator);
        utf16 += separator.len();
        page_starts.push(PageStart {
            page: page.index + 1,
            start: utf16,
        });
        text.push_str(&page_text);
        utf16 += page_text.encode_utf16().count();
        pages_ocr += usize::from(page.ocr);
    }

    let pages_processed = page_starts.len();
    let (kind, reason) = if pages_processed == 0 {
        (
            CoverageKind::Unreadable,
            Some("No searchable text was found. Open the original PDF."),
        )
    } else if pages_processed < page_count {
        (
            CoverageKind::Partial,
            Some("Some pages have no searchable text. Open the original PDF to see them."),
        )
    } else {
        (CoverageKind::Complete, None)
    };

    Ok(Reading {
        text,
        sections: Vec::new(),
        metadata: Metadata {
            format_version: FORMAT_VERSION,
            page_count,
            page_starts,
            coverage: Coverage {
                kind,
                reason: reason.map(str::to_owned),
                pages_processed,
                pages_ocr,
            },
        },
    })
}

fn too_large() -> ApiError {
    ApiError::Other("The PDF contains too much text to import at once.".into())
}

fn without_image_embeds(text: &str) -> String {
    // The PDF original holds the illustrations. Extracted text can reference
    // images that were not returned by OCR, including remote URLs.
    let mut last = 0;
    let mut result = String::new();
    for (event, range) in Parser::new(text).into_offset_iter() {
        if matches!(event, Event::Start(Tag::Image { .. })) && range.start >= last {
            result.push_str(&text[last..range.start]);
            last = range.end;
        }
    }
    result.push_str(&text[last..]);
    result.trim().to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{io::Write, net::TcpListener, thread};

    #[test]
    fn native_and_byok_outputs_follow_the_shared_pdf_result() {
        let cases: Vec<serde_json::Value> = serde_json::from_str(include_str!(
            "../fixtures/imports/pdf-reading-v1.json"
        ))
        .unwrap();
        let schema: serde_json::Value = serde_json::from_str(include_str!(
            "../contracts/imports/pdf-reading-v1.schema.json"
        ))
        .unwrap();
        assert_eq!(
            schema["properties"]["formatVersion"]["const"],
            FORMAT_VERSION
        );
        for case in cases {
            let pages = case["pages"].as_array().unwrap();
            let native_ocr = case["nativeOcr"].as_array().unwrap();
            let expected = &case["expected"];
            let native = assemble(
                pages.len(),
                pages
                    .iter()
                    .enumerate()
                    .map(|(index, page)| image_analysis::PdfPage {
                        index,
                        text: page.as_str().unwrap().into(),
                        ocr: native_ocr.contains(&serde_json::json!(index)),
                    })
                    .collect(),
            )
            .unwrap();
            let raw = serde_json::json!({"pages": pages.iter().enumerate().map(|(index, page)|
                serde_json::json!({"index":index, "markdown":page})).collect::<Vec<_>>()});
            let byok = join_pages(&serde_json::to_vec(&raw).unwrap(), pages.len()).unwrap();
            for reading in [native, byok] {
                assert!(reading.metadata.supported());
                let output = serde_json::to_value(&reading).unwrap();
                for key in ["formatVersion", "pageCount", "text", "pageStarts"] {
                    assert_eq!(output[key], expected[key], "{}", case["name"]);
                }
                assert_eq!(output["coverage"]["kind"], expected["coverage"]);
                for page in &reading.metadata.page_starts {
                    let byte =
                        crate::book_outline::utf16_to_byte(&reading.text, page.start).unwrap();
                    assert_eq!(
                        reading.metadata.page_at(&reading.text, byte),
                        Some(page.page)
                    );
                }
            }
        }
    }

    #[test]
    fn mistral_ocr_sends_pdf_directly_and_preserves_available_pages() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let endpoint = format!("http://{}/v1/ocr", listener.local_addr().unwrap());
        let server = thread::spawn(move || {
            use std::io::{BufRead, BufReader};
            let (mut socket, _) = listener.accept().unwrap();
            let mut reader = BufReader::new(&mut socket);
            let mut headers = String::new();
            loop {
                let mut line = String::new();
                assert!(reader.read_line(&mut line).unwrap() > 0);
                if line == "\r\n" {
                    break;
                }
                headers.push_str(&line);
            }
            assert!(headers.starts_with("POST /v1/ocr HTTP/1.1\r\n"));
            assert!(
                headers
                    .lines()
                    .any(|line| line == "authorization: Bearer test-key")
            );
            let length = headers
                .lines()
                .find_map(|line| line.strip_prefix("content-length: "))
                .unwrap()
                .parse()
                .unwrap();
            let mut body = vec![0; length];
            reader.read_exact(&mut body).unwrap();
            let body: serde_json::Value = serde_json::from_slice(&body).unwrap();
            assert_eq!(
                body["document"]["document_url"],
                "data:application/pdf;base64,JVBERg=="
            );
            let result = r##"{"pages":[{"index":1,"markdown":"Second page"},{"index":0,"markdown":"# First page\n\n![scan](https://example.invalid/scan.jpg)"}]}"##;
            write!(
                socket,
                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{result}",
                result.len()
            )
            .unwrap();
        });
        let text = mistral(
            client::client().unwrap().post(endpoint),
            "test-key",
            b"%PDF",
            2,
        )
        .unwrap();
        server.join().unwrap();
        assert_eq!(text.text, "# First page\n\nSecond page");
        assert_eq!(text.metadata.page_at(&text.text, 14), Some(2));
        let partial = join_pages(br#"{"pages":[{"index":0,"markdown":"Partial"}]}"#, 2).unwrap();
        assert_eq!(partial.metadata.coverage.kind, CoverageKind::Partial);
        assert_eq!(partial.text, "Partial");
        assert!(
            join_pages(
                br#"{"pages":[{"index":0,"markdown":"A"},{"index":0,"markdown":"B"}]}"#,
                2
            )
            .is_err()
        );
    }
}
