use crate::ApiError;
use serde::{Deserialize, Serialize};
use std::io::Write;
use std::process::{Command, Stdio};

#[derive(Clone, Debug, Deserialize, Serialize)]
pub(crate) struct Analysis {
    pub text: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
}

pub(crate) fn analyze(bytes: &[u8]) -> Result<Analysis, ApiError> {
    let output = run(bytes, &[], image_error)?;
    let mut analysis: Analysis = serde_json::from_slice(&output).map_err(|_| image_error())?;
    if analysis
        .description
        .as_ref()
        .is_some_and(|text| text.encode_utf16().count() > 4_000)
    {
        analysis.description = None;
    }
    Ok(analysis)
}

pub(crate) fn preview(bytes: &[u8]) -> Option<Vec<u8>> {
    run(bytes, &["--preview"], image_error).ok()
}

pub(crate) fn read_word(bytes: &[u8]) -> Result<String, ApiError> {
    #[derive(Deserialize)]
    struct Word {
        text: Option<String>,
        error: Option<String>,
    }
    let error = || ApiError::Other("This Mac couldn’t read the Word document.".into());
    let output = run(bytes, &["--word-text"], error)?;
    let result: Word = serde_json::from_slice(&output).map_err(|_| error())?;
    result.text.ok_or_else(|| result.error.map_or_else(error, ApiError::Other))
}

#[derive(Deserialize)]
pub(crate) struct PdfPage {
    pub index: usize,
    pub text: String,
    pub ocr: bool,
}

pub(crate) fn read_pdf(bytes: &[u8], metadata_only: bool) -> Result<(usize, Vec<PdfPage>), ApiError> {
    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct Pdf {
        page_count: usize,
        pages: Vec<PdfPage>,
        error: Option<String>,
    }
    let error = || ApiError::Other("This Mac couldn’t read the PDF.".into());
    let mode = if metadata_only { "--pdf-info" } else { "--pdf" };
    let output = run(bytes, &[mode], error)?;
    let pdf: Pdf = serde_json::from_slice(&output).map_err(|_| error())?;
    if let Some(message) = pdf.error {
        return Err(ApiError::Other(message));
    }
    Ok((pdf.page_count, pdf.pages))
}

fn image_error() -> ApiError {
    ApiError::Other("Apple Vision couldn’t read this image on this Mac.".into())
}

fn run(bytes: &[u8], args: &[&str], error: impl Fn() -> ApiError) -> Result<Vec<u8>, ApiError> {
    let executable = std::env::current_exe().map_err(|_| error())?;
    let directory = executable.parent();
    #[cfg(test)]
    let directory = directory.and_then(|directory| {
        if directory.file_name().is_some_and(|name| name == "deps") {
            directory.parent()
        } else {
            Some(directory)
        }
    });
    let helper = directory
        .into_iter()
        .flat_map(|directory| {
            let packaged = directory.join("Savit Image Analysis");
            let developer = directory.join("savit-image-analysis");
            [packaged, developer]
        })
        .find(|path| path.is_file())
        .ok_or_else(|| {
            ApiError::Other("On-device file processing is missing. Reinstall Savit Offline.".into())
        })?;
    let mut child = Command::new(helper)
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|_| error())?;
    let written = child.stdin.take().ok_or_else(&error)?.write_all(bytes);
    let output = child.wait_with_output().map_err(|_| error())?;
    if written.is_err() || !output.status.success() {
        return Err(error());
    }
    Ok(output.stdout)
}
