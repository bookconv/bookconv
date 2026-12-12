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

pub struct Publication {
    pub title: String,
    pub authors: Vec<String>,
    pub language: String,
    pub identifier: Option<String>,
    pub parts: Vec<Part>,
    pub styles: Vec<Style>,
    pub resources: Vec<Resource>,
    /// (label, href) pairs in reading order.
    pub toc: Vec<(String, String)>,
}
