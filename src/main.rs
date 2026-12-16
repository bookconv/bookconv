use anyhow::{bail, Context, Result};
use bookconv::{
    cbz, convert_file, docx, epub::Book, fb2, htmlbook, md2epub::Options, mobi, plain, Format,
};
use clap::{Parser, Subcommand, ValueEnum};
use rayon::prelude::*;
use std::path::{Path, PathBuf};
use std::time::Instant;

#[derive(Parser)]
#[command(name = "bookconv", version, about = "Fast native ebook conversion")]
struct Cli {
    #[command(subcommand)]
    cmd: Cmd,
}

#[derive(Subcommand)]
enum Cmd {
    /// Convert one ebook or manuscript
    Convert {
        input: PathBuf,
        output: PathBuf,
        /// Render PDF pages as images in a fixed-layout EPUB
        #[arg(long, conflicts_with = "omit_image_descriptions")]
        fixed_layout: bool,
        /// Book title (Markdown, TXT, DOCX, FB2, HTML, PDF, RTF, ODT, TCR, CBZ, or CBT to EPUB)
        #[arg(long)]
        title: Option<String>,
        /// Author name (Markdown, TXT, DOCX, FB2, HTML, PDF, RTF, ODT, TCR, CBZ, or CBT to EPUB)
        #[arg(long)]
        author: Option<String>,
        /// Language code such as en or hi (Markdown, TXT, DOCX, FB2, HTML, PDF, RTF, ODT, TCR, CBZ, or CBT to EPUB)
        #[arg(long)]
        lang: Option<String>,
        /// Exclude image alternative text when converting EPUB or KEPUB to TXT
        #[arg(long)]
        omit_image_descriptions: bool,
    },
    /// Convert every matching file under a folder, in parallel
    Batch {
        dir: PathBuf,
        /// Target format
        #[arg(long, value_enum)]
        to: Target,
        /// Write results here instead of next to each source file
        #[arg(long)]
        out: Option<PathBuf>,
        /// Overwrite outputs that already exist
        #[arg(long)]
        force: bool,
        /// Exclude image alternative text when converting to TXT
        #[arg(long)]
        omit_image_descriptions: bool,
    },
    /// Show metadata for an ebook or manuscript
    Info { file: PathBuf },
}

#[derive(Clone, Copy, ValueEnum)]
enum Target {
    Epub,
    Md,
    Txt,
    Htmlz,
    Mobi,
    Azw3,
    Docx,
    Pdf,
    Rtf,
    Odt,
    Kepub,
}

fn main() {
    let cli = Cli::parse();
    if let Err(e) = run(cli) {
        eprintln!("error: {e:#}");
        std::process::exit(1);
    }
}

fn run(cli: Cli) -> Result<()> {
    match cli.cmd {
        Cmd::Convert {
            input,
            output,
            fixed_layout,
            title,
            author,
            lang,
            omit_image_descriptions,
        } => {
            let start = Instant::now();
            let opts = Options {
                title,
                author,
                language: lang,
            };
            let summary = if fixed_layout {
                if Format::from_path(&input) != Some(Format::Pdf)
                    || Format::from_path(&output) != Some(Format::Epub)
                {
                    bail!("--fixed-layout requires PDF input and EPUB output");
                }
                bookconv::pdf::fixed(&input, &output, &opts)?
            } else if omit_image_descriptions {
                if !matches!(
                    (Format::from_path(&input), Format::from_path(&output)),
                    (Some(Format::Epub | Format::Kepub), Some(Format::Text))
                ) {
                    bail!("--omit-image-descriptions requires EPUB or KEPUB input and TXT output");
                }
                plain::export(&input, &output, plain::ImageDescriptions::Omit)?
            } else {
                convert_file(&input, &output, &opts)?
            };
            println!(
                "{} -> {}  ({}, {:.0?})",
                input.display(),
                output.display(),
                summary,
                start.elapsed()
            );
            Ok(())
        }
        Cmd::Info { file } => info(&file),
        Cmd::Batch {
            dir,
            to,
            out,
            force,
            omit_image_descriptions,
        } => batch(&dir, to, out.as_deref(), force, omit_image_descriptions),
    }
}

fn info(file: &Path) -> Result<()> {
    if Format::from_path(file) == Some(Format::Pdf) {
        let (opts, pages) = bookconv::pdf::info(file, &Options::default())?;
        println!(
            "File:       {}\nFormat:     PDF\nTitle:      {}\nAuthor:     {}\nPages:      {pages}",
            file.display(),
            opts.title.unwrap_or_default(),
            opts.author.unwrap_or_default()
        );
        return Ok(());
    }
    if let Some(format @ (Format::Cbz | Format::Cbt)) = Format::from_path(file) {
        let comic = cbz::Comic::open(file, &Options::default())?;
        println!("File:       {}", file.display());
        println!("Format:     {}", format.extension().to_uppercase());
        println!("Title:      {}", comic.book.title);
        println!("Author:     {}", comic.book.authors.join(", "));
        println!("Language:   {}", comic.book.language);
        println!("Pages:      {}", comic.book.parts.len());
        let direction = if comic.right_to_left() {
            "Right to left"
        } else {
            "Left to right"
        };
        println!("Direction:  {direction}");
        return Ok(());
    }
    if let Some(
        format @ (Format::Tcr
        | Format::Rtf
        | Format::Odt
        | Format::Docx
        | Format::Fb2
        | Format::Html
        | Format::Htmlz
        | Format::Text),
    ) = Format::from_path(file)
    {
        let opts = Options::default();
        let (name, book) = match format {
            Format::Tcr => ("TCR", bookconv::documents::read(file, &opts, format)?),
            Format::Rtf => ("RTF", bookconv::documents::read(file, &opts, format)?),
            Format::Odt => ("ODT", bookconv::documents::read(file, &opts, format)?),
            Format::Fb2 => ("FB2", fb2::read(file, &opts)?),
            Format::Html | Format::Htmlz => ("HTML", htmlbook::read(file, &opts)?),
            Format::Text => ("TXT", plain::read(file, &opts)?),
            _ => ("DOCX", docx::read(file, &opts)?),
        };
        println!("File:       {}", file.display());
        println!("Format:     {name}");
        println!("Title:      {}", book.title);
        println!("Author:     {}", book.authors.join(", "));
        println!("Language:   {}", book.language);
        if !book.metadata.translators.is_empty() {
            println!("Translator: {}", book.metadata.translators.join(", "));
        }
        println!("Headings:   {}", book.toc.len());
        println!(
            "Images:     {}",
            book.resources
                .iter()
                .filter(|res| res.media_type.starts_with("image/"))
                .count()
        );
        return Ok(());
    }
    if Format::from_path(file) == Some(Format::Kindle) {
        let i = mobi::info(file)?;
        let size = std::fs::metadata(file).map(|m| m.len()).unwrap_or(0);
        println!("File:        {}", file.display());
        println!(
            "Title:       {}",
            if i.title.is_empty() { "-" } else { &i.title }
        );
        println!(
            "Author:      {}",
            if i.authors.is_empty() {
                "-".to_string()
            } else {
                i.authors.join(", ")
            }
        );
        println!("Language:    {}", i.language);
        println!("Format:      {}", i.kind);
        println!("Compression: {}", i.compression);
        println!(
            "DRM:         {}",
            if i.drm {
                "yes (cannot be converted)"
            } else {
                "no"
            }
        );
        println!("Text blocks: {}", i.text_records);
        println!("Images:      {}", i.images);
        println!("Size:        {:.1} KB", size as f64 / 1024.0);
        return Ok(());
    }
    let format = Format::from_path(file).with_context(|| {
        format!(
            "unsupported input type: {} (supported: .epub, .kepub.epub, .txt, .docx, .fb2, .fb2.zip, .html, .htmlz, .cbz, .mobi, .azw, .azw3, .prc, .pdb, .pdf, .rtf, .odt, .cbt, .tcr)",
            file.display()
        )
    })?;
    if format == Format::Markdown {
        bail!("info is not supported for Markdown files");
    }
    let book = Book::open(file)?;
    let size = std::fs::metadata(file).map(|m| m.len()).unwrap_or(0);
    let dash = || "-".to_string();
    println!("File:       {}", file.display());
    println!("Title:      {}", book.title.clone().unwrap_or_else(dash));
    println!(
        "Author:     {}",
        if book.authors.is_empty() {
            dash()
        } else {
            book.authors.join(", ")
        }
    );
    println!("Language:   {}", book.language.clone().unwrap_or_else(dash));
    println!(
        "Identifier: {}",
        book.identifier.clone().unwrap_or_else(dash)
    );
    if Format::from_path(file) == Some(Format::Kepub) {
        println!("Format:     Kobo KEPUB");
    }
    println!("EPUB:       {}", book.version.clone().unwrap_or_else(dash));
    println!("Chapters:   {}", book.spine.len());
    println!("Images:     {}", book.image_count());
    println!("Size:       {:.1} KB", size as f64 / 1024.0);
    Ok(())
}

fn collect(dir: &Path, want: &[Format], found: &mut Vec<PathBuf>) -> Result<()> {
    for entry in
        std::fs::read_dir(dir).with_context(|| format!("cannot read folder {}", dir.display()))?
    {
        let entry = entry?;
        let file_type = entry.file_type()?;
        let path = entry.path();
        if file_type.is_dir() {
            collect(&path, want, found)?;
        } else if !file_type.is_symlink()
            && Format::from_path(&path).is_some_and(|f| want.contains(&f))
        {
            found.push(path);
        }
    }
    Ok(())
}

fn batch(
    dir: &Path,
    to: Target,
    out: Option<&Path>,
    force: bool,
    omit_image_descriptions: bool,
) -> Result<()> {
    if omit_image_descriptions && !matches!(to, Target::Txt) {
        bail!("--omit-image-descriptions requires --to txt");
    }
    let (sources, target): (&[Format], &str) = match to {
        Target::Epub => (
            &[
                Format::Markdown,
                Format::Text,
                Format::Kindle,
                Format::Docx,
                Format::Fb2,
                Format::Html,
                Format::Htmlz,
                Format::Cbz,
                Format::Cbt,
                Format::Pdf,
                Format::Tcr,
                Format::Rtf,
                Format::Odt,
            ],
            "epub",
        ),
        Target::Md => (
            &[
                Format::Epub,
                Format::Kepub,
                Format::Kindle,
                Format::Pdf,
                Format::Odt,
                Format::Tcr,
                Format::Rtf,
            ],
            "md",
        ),
        Target::Txt if !omit_image_descriptions => {
            (&[Format::Epub, Format::Kepub, Format::Pdf], "txt")
        }
        Target::Txt => (&[Format::Epub, Format::Kepub], "txt"),
        Target::Pdf => (&[Format::Epub, Format::Kepub], "pdf"),
        Target::Odt => (&[Format::Epub, Format::Kepub], "odt"),
        Target::Rtf => (&[Format::Epub, Format::Kepub], "rtf"),
        Target::Kepub => (&[Format::Epub], "kepub.epub"),
        Target::Htmlz => (&[Format::Epub, Format::Kepub], "htmlz"),
        Target::Mobi => (&[Format::Epub, Format::Kepub], "mobi"),
        Target::Docx => (&[Format::Epub, Format::Kepub], "docx"),
        Target::Azw3 => (&[Format::Epub, Format::Kepub], "azw3"),
    };
    let mut files = Vec::new();
    collect(dir, sources, &mut files)?;
    files.sort();
    if files.is_empty() {
        bail!(
            "no files to convert to .{} found under {}",
            target,
            dir.display()
        );
    }
    if let Some(o) = out {
        std::fs::create_dir_all(o).with_context(|| format!("cannot create {}", o.display()))?;
    }

    let mut jobs = Vec::with_capacity(files.len());
    let mut seen_outputs: std::collections::HashMap<PathBuf, &Path> =
        std::collections::HashMap::with_capacity(files.len());
    for input in &files {
        let name = input.with_extension(target);
        let output = match out {
            Some(o) => o.join(name.file_name().unwrap_or_default()),
            None => name,
        };
        if let Some(first) = seen_outputs.insert(output.clone(), input.as_path()) {
            bail!(
                "output path collision: both {} and {} map to {}",
                first.display(),
                input.display(),
                output.display()
            );
        }
        jobs.push((input.as_path(), output));
    }

    #[derive(Clone, Copy, PartialEq, Eq)]
    enum BatchOutcome {
        Converted,
        Skipped,
        Failed,
    }

    let start = Instant::now();
    let opts = Options::default();
    let results: Vec<BatchOutcome> = jobs
        .par_iter()
        .map(|(input, output)| {
            if output.exists() && !force {
                println!("skip  {} (output exists; use --force)", input.display());
                return BatchOutcome::Skipped;
            }
            let result = if omit_image_descriptions {
                plain::export(input, output, plain::ImageDescriptions::Omit)
            } else {
                convert_file(input, output, &opts)
            };
            match result {
                Ok(summary) => {
                    println!("ok    {} ({})", input.display(), summary);
                    BatchOutcome::Converted
                }
                Err(e) => {
                    eprintln!("FAIL  {}: {e:#}", input.display());
                    BatchOutcome::Failed
                }
            }
        })
        .collect();

    let count = |v: BatchOutcome| results.iter().filter(|&&r| r == v).count();
    println!(
        "\n{} converted, {} skipped, {} failed in {:.2?}",
        count(BatchOutcome::Converted),
        count(BatchOutcome::Skipped),
        count(BatchOutcome::Failed),
        start.elapsed()
    );
    if count(BatchOutcome::Failed) > 0 {
        bail!(
            "{} file(s) could not be converted",
            count(BatchOutcome::Failed)
        );
    }
    Ok(())
}
