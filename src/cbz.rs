//! Import ZIP comics as pre-paginated EPUB without re-encoding page artwork.

use crate::epubwrite::{self, FixedLayout};
use crate::publication::{Part, Publication, PublicationMetadata, Resource, Style, TocEntry};
use crate::util::{raster_type, xml_escape};
use anyhow::{ensure, Context, Result};
use std::cmp::Ordering;
use std::fmt::Write as _;
use std::fs::File;
use std::io::{self, Read};
use std::path::Path;
use zip::ZipArchive;

const MAX_ENTRIES: usize = 16_384;
const MAX_PAGES: usize = 4_096;
const MAX_PAGE_BYTES: u64 = 64 * 1024 * 1024;
const MAX_BOOK_BYTES: u64 = 2 * 1024 * 1024 * 1024;
const HEADER_BYTES: u64 = 1024 * 1024;

pub struct Comic {
    archive: ZipArchive<File>,
    pages: Vec<Page>,
    pub book: Publication,
    layout: FixedLayout,
}

struct Page {
    index: usize,
    name: String,
    size: u64,
    crc: u32,
}

impl Comic {
    pub fn open(input: &Path, opts: &crate::md2epub::Options) -> Result<Self> {
        let file = File::open(input).with_context(|| format!("cannot read {}", input.display()))?;
        let file = if crate::Format::from_path(input) == Some(crate::Format::Cbt) {
            repack_tar(file)?
        } else {
            file
        };
        Self::from_file(file, input, opts)
    }

    pub(crate) fn from_file(
        file: File,
        input: &Path,
        opts: &crate::md2epub::Options,
    ) -> Result<Self> {
        let mut archive = ZipArchive::new(file).context("cannot open CBZ archive")?;
        ensure!(archive.len() <= MAX_ENTRIES, "too many CBZ entries");
        let mut pages = Vec::new();
        let mut sidecar = None;
        let mut expanded = 0;
        for index in 0..archive.len() {
            let entry = archive.by_index_raw(index)?;
            if entry.is_dir()
                || entry.is_symlink()
                || entry.enclosed_name().is_none()
                || entry
                    .name()
                    .split(['/', '\\'])
                    .any(|part| part.starts_with('.') || part.eq_ignore_ascii_case("__MACOSX"))
            {
                continue;
            }
            let name = entry.name();
            if name.eq_ignore_ascii_case("ComicInfo.xml") && entry.size() <= HEADER_BYTES {
                sidecar = Some(index);
            }
            let extension = Path::new(name).extension().and_then(|value| value.to_str());
            if extension.is_some_and(|ext| {
                matches!(
                    ext.to_ascii_lowercase().as_str(),
                    "jpg" | "jpeg" | "png" | "gif" | "webp"
                )
            }) {
                ensure!(
                    entry.size() <= MAX_PAGE_BYTES,
                    "CBZ page is too large: {name}"
                );
                expanded += entry.size();
                ensure!(expanded <= MAX_BOOK_BYTES, "CBZ page data exceeds 2 GiB");
                pages.push(Page {
                    index,
                    name: name.to_owned(),
                    size: entry.size(),
                    crc: entry.crc32(),
                });
                ensure!(pages.len() <= MAX_PAGES, "too many CBZ pages");
            }
        }
        ensure!(!pages.is_empty(), "CBZ has no JPEG, PNG, GIF or WebP pages");
        pages.sort_unstable_by(|a, b| natural_cmp(&a.name, &b.name));

        let comic_info = sidecar
            .and_then(|index| read_comic_info(&mut archive, index).ok())
            .unwrap_or_default();
        let document = roxmltree::Document::parse(&comic_info).ok();
        let root = document
            .as_ref()
            .map(|doc| doc.root_element())
            .filter(|root| root.has_tag_name("ComicInfo"));
        let field = |name| {
            root?
                .children()
                .find(|child| child.has_tag_name(name))?
                .text()
                .map(str::trim)
                .filter(|text| !text.is_empty())
        };
        let credits = [
            ("edt", "Editor"),
            ("art", "Penciller"),
            ("art", "Inker"),
            ("clr", "Colorist"),
            ("art", "Letterer"),
            ("cov", "CoverArtist"),
        ]
        .into_iter()
        .flat_map(|(role, key)| names(field(key)).into_iter().map(move |name| (role, name)))
        .collect();
        let mut cover = None;
        let mut bookmarks = vec![None; pages.len()];
        if let Some(page_info) =
            root.and_then(|root| root.children().find(|n| n.has_tag_name("Pages")))
        {
            for item in page_info.children().filter(|n| n.has_tag_name("Page")) {
                let Some(index) = item
                    .attribute("Image")
                    .and_then(|v| v.parse::<usize>().ok())
                    .filter(|&i| i < pages.len())
                else {
                    continue;
                };
                if item
                    .attribute("Type")
                    .is_some_and(|v| v.split(',').any(|t| t.trim() == "FrontCover"))
                {
                    cover.get_or_insert(index);
                }
                if let Some(label) = item
                    .attribute("Bookmark")
                    .map(str::trim)
                    .filter(|label| !label.is_empty())
                {
                    bookmarks[index] = Some(label);
                }
            }
        }

        let layout = FixedLayout {
            rtl: field("Manga")
                .is_some_and(|value| value.eq_ignore_ascii_case("YesAndRightToLeft")),
            cover_page: cover.unwrap_or(0),
            identifier_seed: String::new(),
            credits,
        };
        let series_title = || {
            let series = field("Series")?;
            Some(match field("Number") {
                Some(number) => format!("{series} #{number}"),
                None => series.to_owned(),
            })
        };
        let mut book = Publication {
            title: opts.title.clone().or_else(|| field("Title").map(str::to_owned))
                .or_else(series_title)
                .unwrap_or_else(|| input.file_stem().unwrap_or_default().to_string_lossy().into_owned()),
            authors: opts.author.clone().map_or_else(|| names(field("Writer")), |name| vec![name]),
            language: opts.language.clone().or_else(|| field("LanguageISO").map(str::to_owned))
                .unwrap_or_else(|| "und".to_owned()),
            identifier: None,
            metadata: PublicationMetadata {
                translators: names(field("Translator")),
                publisher: field("Publisher").map(str::to_owned),
                description: field("Summary").map(str::to_owned),
                subjects: names(field("Genre")).into_iter().chain(names(field("Tags"))).collect(),
                ..PublicationMetadata::default()
            },
            parts: Vec::with_capacity(pages.len()),
            styles: vec![Style {
                name: "comic.css".to_owned(),
                content: "html,body{margin:0;width:100%;height:100%}img{display:block;width:100%;height:100%}".to_owned(),
                media_type: "text/css",
            }],
            resources: Vec::with_capacity(pages.len()),
            toc: Vec::new(),
        };
        let mut layout = layout;
        let language = xml_escape(&book.language);
        for (index, page) in pages.iter().enumerate() {
            let (extension, media_type, dimensions) = page_header(&mut archive, page)
                .with_context(|| format!("cannot read CBZ page {}", page.name))?;
            let number = index + 1;
            let name = format!("page-{number:04}.xhtml");
            let image = format!("image-{number:04}.{extension}");
            let label = bookmarks[index].map_or_else(|| format!("Page {number}"), str::to_owned);
            let text = xml_escape(&label);
            let imagesize::ImageSize { width, height } = dimensions;
            let xhtml = format!(
                "<?xml version=\"1.0\" encoding=\"utf-8\"?>\n<!DOCTYPE html>\n\
<html xmlns=\"http://www.w3.org/1999/xhtml\" lang=\"{language}\" xml:lang=\"{language}\">\n\
<head><title>{text}</title><meta name=\"viewport\" content=\"width={width}, height={height}\"/>\
<link rel=\"stylesheet\" href=\"comic.css\"/></head>\n\
<body><img src=\"{image}\" alt=\"{text}\"/></body></html>\n"
            );
            if index == 0 || bookmarks[index].is_some() {
                book.toc.push(TocEntry {
                    label,
                    href: name.clone(),
                    depth: 0,
                });
            }
            book.parts.push(Part { name, xhtml });
            book.resources.push(Resource {
                name: image,
                media_type,
                data: Vec::new(),
                cover: index == layout.cover_page,
            });
            write!(layout.identifier_seed, "{:08x}:{};", page.crc, page.size)?;
        }
        Ok(Self {
            archive,
            pages,
            book,
            layout,
        })
    }

    pub fn right_to_left(&self) -> bool {
        self.layout.rtl
    }

    pub fn write(&mut self, output: &Path) -> Result<()> {
        let parent = output
            .parent()
            .filter(|path| !path.as_os_str().is_empty())
            .unwrap_or_else(|| Path::new("."));
        let mut temp = tempfile::NamedTempFile::new_in(parent)
            .with_context(|| format!("cannot create output beside {}", output.display()))?;
        epubwrite::write_package(
            &self.book,
            temp.as_file_mut(),
            Some(&self.layout),
            |i, out| {
                let page = &self.pages[i];
                let entry = self.archive.by_index(page.index)?;
                let written = io::copy(&mut entry.take(page.size + 1), out)
                    .with_context(|| format!("cannot copy CBZ page {}", page.name))?;
                ensure!(
                    written == page.size,
                    "incorrect CBZ page size: {}",
                    page.name
                );
                Ok(())
            },
        )?;
        temp.persist(output)
            .with_context(|| format!("cannot write {}", output.display()))?;
        Ok(())
    }
}

fn read_comic_info(archive: &mut ZipArchive<File>, index: usize) -> Result<String> {
    let mut bytes = Vec::new();
    archive
        .by_index(index)?
        .take(HEADER_BYTES + 1)
        .read_to_end(&mut bytes)?;
    ensure!(bytes.len() as u64 <= HEADER_BYTES, "ComicInfo is too large");
    if let Some((encoding, offset)) = encoding_rs::Encoding::for_bom(&bytes) {
        let (text, errors) = encoding.decode_without_bom_handling(&bytes[offset..]);
        ensure!(!errors, "invalid ComicInfo text encoding");
        Ok(text.into_owned())
    } else {
        Ok(String::from_utf8(bytes)?)
    }
}

fn names(text: Option<&str>) -> Vec<String> {
    text.unwrap_or_default()
        .split(',')
        .map(str::trim)
        .filter(|name| !name.is_empty())
        .map(str::to_owned)
        .collect()
}

type PageHeader = (&'static str, &'static str, imagesize::ImageSize);

fn page_header(archive: &mut ZipArchive<File>, page: &Page) -> Result<PageHeader> {
    let mut entry = archive.by_index(page.index)?.take(HEADER_BYTES);
    let mut header = Vec::new();
    for limit in [64, 4096, 65_536, HEADER_BYTES] {
        let read = Read::by_ref(&mut entry)
            .take(limit - header.len() as u64)
            .read_to_end(&mut header)?;
        let (extension, media_type) =
            raster_type(&header).context("unsupported image signature")?;
        if let Ok(dimensions) = imagesize::blob_size(&header) {
            ensure!(
                dimensions.width > 0 && dimensions.height > 0,
                "invalid image dimensions"
            );
            return Ok((extension, media_type, dimensions));
        }
        if read == 0 {
            break;
        }
    }
    anyhow::bail!("image dimensions are missing or outside the first MiB")
}

fn natural_cmp(a: &str, b: &str) -> Ordering {
    let (mut left, mut right) = (a.as_bytes(), b.as_bytes());
    while let (Some(&x), Some(&y)) = (left.first(), right.first()) {
        if x.is_ascii_digit() && y.is_ascii_digit() {
            let left_end = left.iter().take_while(|c| c.is_ascii_digit()).count();
            let right_end = right.iter().take_while(|c| c.is_ascii_digit()).count();
            let significant = |digits: &[u8]| digits.iter().take_while(|&&c| c == b'0').count();
            let left_value = &left[significant(&left[..left_end])..left_end];
            let right_value = &right[significant(&right[..right_end])..right_end];
            let order = left_value
                .len()
                .cmp(&right_value.len())
                .then(left_value.cmp(right_value));
            if order != Ordering::Equal {
                return order;
            }
            left = &left[left_end..];
            right = &right[right_end..];
        } else {
            let order = x.to_ascii_lowercase().cmp(&y.to_ascii_lowercase());
            if order != Ordering::Equal {
                return order;
            }
            left = &left[1..];
            right = &right[1..];
        }
    }
    left.len().cmp(&right.len()).then(a.cmp(b))
}

// Keep TAR paths inside the archive. Never unpack links or files on disk.
fn repack_tar(file: File) -> Result<File> {
    let mut archive = tar::Archive::new(file);
    let mut zip = zip::ZipWriter::new(tempfile::tempfile()?);
    let mut total = 0;
    for (index, entry) in archive.entries()?.enumerate() {
        ensure!(index < MAX_ENTRIES, "too many CBT entries");
        let mut entry = entry.context("invalid CBT archive")?;
        if !entry.header().entry_type().is_file() {
            continue;
        }
        let path = entry.path()?;
        let path = path.strip_prefix(".").unwrap_or(&path);
        if !path
            .components()
            .all(|part| matches!(part, std::path::Component::Normal(_)))
        {
            continue;
        }
        let name = path.to_string_lossy();
        if !name.eq_ignore_ascii_case("ComicInfo.xml")
            && !matches!(
                path.extension()
                    .and_then(|e| e.to_str())
                    .unwrap_or_default()
                    .to_ascii_lowercase()
                    .as_str(),
                "jpg" | "jpeg" | "png" | "gif" | "webp"
            )
        {
            continue;
        }
        ensure!(entry.size() <= MAX_PAGE_BYTES, "CBT page too large");
        total += entry.size();
        ensure!(total <= MAX_BOOK_BYTES, "CBT exceeds 2 GiB");
        zip.start_file(
            name,
            zip::write::SimpleFileOptions::default()
                .compression_method(zip::CompressionMethod::Stored),
        )?;
        io::copy(&mut entry, &mut zip)?;
    }
    Ok(zip.finish()?)
}
