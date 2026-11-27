//! Document notes arrive independently from passage-linked annotations.
use scraper::{Html, Selector};
use std::sync::OnceLock;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct DocumentNotes {
    pub text: String,
    pub images: Vec<String>,
    pub image_count: usize,
}

impl DocumentNotes {
    pub(crate) fn new(text: &str, html: Option<&str>) -> Self {
        static IMAGES: OnceLock<Selector> = OnceLock::new();
        let all_images: Vec<String> = html
            .map(|html| {
                Html::parse_fragment(html)
                    .select(IMAGES.get_or_init(|| Selector::parse("img[src]").unwrap()))
                    .filter_map(|image| image.value().attr("src"))
                    .map(str::to_owned)
                    .collect()
            })
            .unwrap_or_default();
        let image_count = all_images.len();
        Self {
            // Native rich text includes an object-replacement character for an
            // image. The image gets its own presentation, not an empty glyph.
            text: text.replace('\u{fffc}', "").trim().to_owned(),
            images: all_images.into_iter().take(32).collect(),
            image_count,
        }
    }

    pub(crate) fn has_content(&self) -> bool {
        !self.text.is_empty() || !self.images.is_empty()
    }

    pub(crate) fn bytes(&self) -> usize {
        self.text.len() + self.images.iter().map(String::len).sum::<usize>()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mobile_image_and_caption_remain_a_note_without_a_passage_anchor() {
        let notes = DocumentNotes::new(
            "\u{fffc}\nPage 43",
            Some("<html><p><img src=\"file:///phone/tmp/page.jpg\" /></p><p>Page 43</p></html>"),
        );
        assert_eq!(notes.text, "Page 43");
        assert_eq!(notes.images, ["file:///phone/tmp/page.jpg"]);
        assert!(notes.has_content());
        assert!(
            DocumentNotes::new("\u{fffc}", Some("<p><img src=\"file:///photo.jpg\"></p>"))
                .has_content()
        );
        assert!(!DocumentNotes::new("\n", Some("<p><br></p>")).has_content());
    }
}
