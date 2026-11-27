//! Extract slide text directly from the Open XML package, in presentation order.
use crate::{ApiError, file_imports::push_literal_markdown};
use roxmltree::{Document, Node, ParsingOptions};
use std::{
    collections::HashMap,
    io::{Cursor, Read, Write},
};
use zip::{CompressionMethod, ZipArchive, ZipWriter, write::SimpleFileOptions};

const PACKAGE_REL: &str = "http://schemas.openxmlformats.org/package/2006/relationships";
const OFFICE_REL: [&str; 2] = [
    "http://schemas.openxmlformats.org/officeDocument/2006/relationships",
    "http://purl.oclc.org/ooxml/officeDocument/relationships",
];
const PRESENTATION: [&str; 2] = [
    "http://schemas.openxmlformats.org/presentationml/2006/main",
    "http://purl.oclc.org/ooxml/presentationml/main",
];
const DRAWING: [&str; 2] = [
    "http://schemas.openxmlformats.org/drawingml/2006/main",
    "http://purl.oclc.org/ooxml/drawingml/main",
];

const MAX_PART: usize = 4 * 1024 * 1024;
const MAX_XML: usize = 64 * 1024 * 1024;
const MAX_TEXT: usize = 8 * 1024 * 1024;

#[derive(Default)]
pub(crate) struct Extraction {
    pub text: String,
    pub preview: Option<Vec<u8>>,
}

pub(crate) fn extract(
    bytes: &[u8],
    active: impl Fn() -> bool,
) -> Result<Option<Extraction>, ApiError> {
    let mut deck = Deck {
        zip: ZipArchive::new(Cursor::new(bytes)).map_err(|_| unreadable())?,
        xml_remaining: MAX_XML,
    };
    let package = deck.read("_rels/.rels")?;
    let package = parse(&package)?;
    let presentation = package
        .root_element()
        .children()
        .find(|node| is_relationship(*node, "/officeDocument"))
        .and_then(|node| target(node, ""))
        .ok_or_else(unreadable)?;
    let presentation_xml = deck.read(&presentation)?;
    let presentation_xml = parse(&presentation_xml)?;
    let root = presentation_xml.root_element();
    if !element(root, &PRESENTATION, "presentation") {
        return Err(unreadable());
    }
    let Some(slides) = root
        .children()
        .find(|node| element(*node, &PRESENTATION, "sldIdLst"))
    else {
        return Ok(Some(Extraction::default()));
    };
    let mut slide_ids = slides
        .children()
        .filter(|node| element(*node, &PRESENTATION, "sldId"))
        .peekable();
    if slide_ids.peek().is_none() {
        return Ok(Some(Extraction::default()));
    }
    let directory = presentation
        .rsplit_once('/')
        .map_or("", |(parent, _)| parent);
    let relationships = deck.read(&relationship_part(&presentation))?;
    let relationships = parse(&relationships)?;
    let relationships: HashMap<_, _> = relationships
        .root_element()
        .children()
        .filter(|node| is_relationship(*node, "/slide"))
        .filter_map(|node| Some((node.attribute("Id")?, node)))
        .collect();

    let mut markdown = String::new();
    let mut preview_edits = HashMap::new();
    for (index, slide) in slide_ids.enumerate() {
        if !active() {
            return Ok(None);
        }
        let id = OFFICE_REL
            .iter()
            .find_map(|namespace| slide.attribute((*namespace, "id")))
            .ok_or_else(unreadable)?;
        let part = relationships
            .get(id)
            .and_then(|node| target(*node, directory))
            .ok_or_else(unreadable)?;
        let slide_relationships = relationship_part(&part);
        if let Some(xml) = deck.preview_relationships(&slide_relationships)? {
            preview_edits.insert(slide_relationships, xml);
        }
        let slide_xml = deck.read(&part)?;
        let slide_xml = parse(&slide_xml)?;
        if !element(slide_xml.root_element(), &PRESENTATION, "sld") {
            return Err(unreadable());
        }

        let mut heading = false;
        for paragraph in slide_xml
            .descendants()
            .filter(|node| element(*node, &DRAWING, "p"))
        {
            let mut line = String::new();
            for run in paragraph.children() {
                if element(run, &DRAWING, "br") {
                    line.push(' ');
                } else if let Some(text) = run
                    .children()
                    .find(|node| element(*node, &DRAWING, "t"))
                    .and_then(|node| node.text())
                {
                    line.push_str(text);
                }
            }
            let text = line.trim();
            if text.is_empty() {
                continue;
            }
            if !heading {
                markdown.push_str(&format!("## Slide {}\n\n", index + 1));
                heading = true;
            }
            push_literal_markdown(&mut markdown, text);
            markdown.push_str("\n\n");
            if markdown.len() > MAX_TEXT {
                return Err(too_large());
            }
        }
    }
    let preview = deck.preview_copy(preview_edits, &active)?;
    Ok(active().then_some(Extraction {
        text: markdown,
        preview,
    }))
}

struct Deck<'a> {
    zip: ZipArchive<Cursor<&'a [u8]>>,
    xml_remaining: usize,
}

impl Deck<'_> {
    fn read(&mut self, part: &str) -> Result<String, ApiError> {
        let file = self.zip.by_name(part).map_err(|_| unreadable())?;
        let limit = MAX_PART.min(self.xml_remaining);
        if file.size() > limit as u64 {
            return Err(too_large());
        }
        let mut xml = Vec::new();
        file.take(limit as u64 + 1)
            .read_to_end(&mut xml)
            .map_err(|_| unreadable())?;
        if xml.len() > limit {
            return Err(too_large());
        }
        self.xml_remaining -= xml.len();
        let encoding = if xml.starts_with(&[0xff, 0xfe]) {
            Some(u16::from_le_bytes as fn([u8; 2]) -> u16)
        } else if xml.starts_with(&[0xfe, 0xff]) {
            Some(u16::from_be_bytes as fn([u8; 2]) -> u16)
        } else {
            None
        };
        if let Some(decode) = encoding {
            if !xml.len().is_multiple_of(2) {
                return Err(unreadable());
            }
            return char::decode_utf16(
                xml[2..]
                    .chunks_exact(2)
                    .map(|bytes| decode([bytes[0], bytes[1]])),
            )
            .collect::<Result<String, _>>()
            .map_err(|_| unreadable());
        }
        String::from_utf8(xml).map_err(|_| unreadable())
    }

    fn preview_relationships(&mut self, part: &str) -> Result<Option<String>, ApiError> {
        if self.zip.index_for_name(part).is_none() {
            return Ok(None);
        }
        let xml = self.read(part)?;
        let parsed = parse(&xml)?;
        let root = parsed.root_element();
        let mut notes = root
            .children()
            .rev()
            .filter(|node| is_relationship(*node, "/notesSlide"))
            .peekable();
        if notes.peek().is_none() {
            return Ok(None);
        }
        // Quick Look can reject decks with speaker notes. Its slide-only copy
        // leaves slide parts intact and omits the relationships to those notes.
        let start = root.range().start;
        let mut preview = xml[root.range()].to_owned();
        for note in notes {
            let range = note.range();
            preview.replace_range(range.start - start..range.end - start, "");
        }
        Ok(Some(preview))
    }

    fn preview_copy(
        &mut self,
        edits: HashMap<String, String>,
        active: &impl Fn() -> bool,
    ) -> Result<Option<Vec<u8>>, ApiError> {
        if edits.is_empty() {
            return Ok(None);
        }
        let mut output = ZipWriter::new(Cursor::new(Vec::new()));
        let options = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);
        for index in 0..self.zip.len() {
            if !active() {
                return Ok(None);
            }
            let file = self.zip.by_index_raw(index).map_err(|_| unreadable())?;
            let name = file.name().map_err(|_| unreadable())?;
            if let Some(xml) = edits.get(name.as_ref()) {
                output
                    .start_file(name, options)
                    .map_err(|_| unreadable())?;
                output.write_all(xml.as_bytes()).map_err(|_| unreadable())?;
            } else {
                output.raw_copy_file(file).map_err(|_| unreadable())?;
            }
        }
        let preview = output.finish().map_err(|_| unreadable())?.into_inner();
        if preview.len() > crate::store::file_imports::MAX_BYTES {
            return Err(too_large());
        }
        Ok(Some(preview))
    }
}

fn relationship_part(part: &str) -> String {
    match part.rsplit_once('/') {
        Some((directory, name)) => format!("{directory}/_rels/{name}.rels"),
        None => format!("_rels/{part}.rels"),
    }
}

fn parse(xml: &str) -> Result<Document<'_>, ApiError> {
    Document::parse_with_options(
        xml,
        ParsingOptions {
            nodes_limit: 240_000,
            ..Default::default()
        },
    )
    .map_err(|error| match error {
        roxmltree::Error::NodesLimitReached => too_large(),
        _ => unreadable(),
    })
}

fn element(node: Node<'_, '_>, namespaces: &[&str], name: &str) -> bool {
    node.is_element()
        && node.tag_name().name() == name
        && node
            .tag_name()
            .namespace()
            .is_some_and(|namespace| namespaces.contains(&namespace))
}

fn is_relationship(node: Node<'_, '_>, suffix: &str) -> bool {
    element(node, &[PACKAGE_REL], "Relationship")
        && node.attribute("Type").is_some_and(|value| {
            OFFICE_REL
                .iter()
                .any(|namespace| value.strip_prefix(namespace) == Some(suffix))
        })
}

fn target(node: Node<'_, '_>, directory: &str) -> Option<String> {
    if !matches!(node.attribute("TargetMode"), None | Some("Internal")) {
        return None;
    }
    let part = node.attribute("Target")?;
    if part.is_empty() || part.contains(['\\', ':', '?', '#']) {
        return None;
    }
    let (mut segments, relative) = if let Some(absolute) = part.strip_prefix('/') {
        (Vec::new(), absolute)
    } else {
        (
            directory
                .split('/')
                .filter(|segment| !segment.is_empty())
                .collect(),
            part,
        )
    };
    for segment in relative.split('/') {
        match segment {
            "" => return None,
            "." => {}
            ".." => {
                segments.pop()?;
            }
            name => segments.push(name),
        }
    }
    (!segments.is_empty()).then(|| segments.join("/"))
}

fn unreadable() -> ApiError {
    ApiError::Other("This Mac couldn’t read the PowerPoint deck.".into())
}

fn too_large() -> ApiError {
    ApiError::Other("This PowerPoint deck contains too much content to import at once.".into())
}
