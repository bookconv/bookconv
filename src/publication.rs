//! Format-neutral book model produced by readers and consumed by the EPUB writer.

pub struct Part {
    /// File name inside the book, such as `part0001.xhtml`.
    pub name: String,
    /// A complete XHTML document.
    pub xhtml: String,
}

pub struct Style {
    pub name: String,
    pub content: String,
    pub media_type: &'static str,
}

pub struct Resource {
    pub name: String,
    pub media_type: &'static str,
    pub data: Vec<u8>,
    pub cover: bool,
}

pub struct TocEntry {
    pub label: String,
    pub href: String,
    /// Zero for top-level entries, increasing by one for each nested level.
    pub depth: usize,
}

#[derive(Default)]
pub struct MediaOverlays {
    pub documents: Vec<Overlay>,
    pub metadata: Vec<OverlayMetadata>,
}

pub struct Overlay {
    pub chapters: Vec<usize>,
    pub smil: String,
}

pub struct OverlayMetadata {
    pub property: String,
    pub refines: Option<usize>,
    pub value: String,
}

#[derive(Default)]
pub struct PublicationMetadata {
    pub translators: Vec<String>,
    pub publisher: Option<String>,
    pub description: Option<String>,
    pub subjects: Vec<String>,
    pub page_progression: Option<&'static str>,
    pub media_overlays: MediaOverlays,
}

pub struct Publication {
    pub title: String,
    pub authors: Vec<String>,
    pub language: String,
    pub identifier: Option<String>,
    pub metadata: PublicationMetadata,
    pub parts: Vec<Part>,
    pub styles: Vec<Style>,
    pub resources: Vec<Resource>,
    /// Entries in reading order.
    pub toc: Vec<TocEntry>,
}
