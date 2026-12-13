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
        /// Book title (Markdown, TXT, DOCX, FB2, HTML, or CBZ to EPUB)
        #[arg(long)]
        title: Option<String>,
        /// Author name (Markdown, TXT, DOCX, FB2, HTML, or CBZ to EPUB)
        #[arg(long)]
        author: Option<String>,
        /// Language code such as en or hi (Markdown, TXT, DOCX, FB2, HTML, or CBZ to EPUB)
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
    Kepub,
}

/// Run `work` the way `convert_file` runs a conversion: on a thread with a
/// large stack, with a panic reported as an error for this file rather than
/// ending the program (and, in a batch, every other file with it).
fn on_worker<T: Send>(file: &Path, work: impl FnOnce() -> Result<T> + Send) -> Result<T> {
    std::thread::scope(|scope| {
        let worker = std::thread::Builder::new()
            .name("bookconv-worker".to_string())
            .stack_size(256 * 1024 * 1024)
            .spawn_scoped(scope, work);
        match worker {
            Ok(handle) => handle.join().unwrap_or_else(|panic| {
                let reason = panic
                    .downcast_ref::<&str>()
                    .map(|s| s.to_string())
                    .or_else(|| panic.downcast_ref::<String>().cloned())
                    .unwrap_or_else(|| "unknown panic".to_string());
                bail!("cannot read {}: internal error: {reason}", file.display())
            }),
            Err(e) => bail!("cannot start a worker for {}: {e}", file.display()),
        }
    })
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
            let summary = if omit_image_descriptions {
                if !matches!(
                    (Format::from_path(&input), Format::from_path(&output)),
                    (Some(Format::Epub | Format::Kepub), Some(Format::Text))
                ) {
                    bail!("--omit-image-descriptions requires EPUB or KEPUB input and TXT output");
                }
                on_worker(&input, || plain::export(&input, &output, plain::ImageDescriptions::Omit))?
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
        Cmd::Info { file } => on_worker(&file, || info(&file)),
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
    if Format::from_path(file) == Some(Format::Cbz) {
        let comic = cbz::Comic::open(file, &Options::default())?;
        println!("File:       {}", file.display());
        println!("Format:     CBZ");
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
        format @ (Format::Docx | Format::Fb2 | Format::Html | Format::Htmlz | Format::Text),
    ) = Format::from_path(file)
    {
        let opts = Options::default();
        let (name, book) = match format {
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
        let path = entry.path();
        // A linked folder is not followed: a link back up the tree would
        // otherwise convert the same books again and again.
        if entry.file_type().map_or(false, |t| t.is_dir()) {
            collect(&path, want, found)?;
        } else if Format::from_path(&path).map_or(false, |f| want.contains(&f)) {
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
            ],
            "epub",
        ),
        Target::Md => (&[Format::Epub, Format::Kepub, Format::Kindle], "md"),
        Target::Txt => (&[Format::Epub, Format::Kepub], "txt"),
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

    let start = Instant::now();
    let opts = Options::default();
    // Two sources can map to one output name: the same title in two formats,
    // or the same file name in two folders when --out flattens them. The
    // first keeps the name and the rest are reported as failures, so one
    // book never silently replaces another.
    let mut claimed: std::collections::HashMap<String, &PathBuf> = std::collections::HashMap::new();
    let jobs: Vec<(&PathBuf, PathBuf, Option<&PathBuf>)> = files
        .iter()
        .map(|input| {
            let name = input.with_extension(target);
            let output = match out {
                Some(o) => o.join(name.file_name().unwrap_or_default()),
                None => name,
            };
            // Compared without case: most Mac and Windows disks treat
            // Book.epub and book.epub as one file.
            let key = output.to_string_lossy().to_lowercase();
            let clash = claimed.get(&key).copied();
            if clash.is_none() {
                claimed.insert(key, input);
            }
            (input, output, clash)
        })
        .collect();
    // 0 = converted, 1 = skipped, 2 = failed
    let results: Vec<u8> = jobs
        .par_iter()
        .map(|(input, output, clash)| {
            let (input, output) = (*input, output);
            if let Some(other) = clash {
                eprintln!(
                    "FAIL  {}: its output {} is already taken by {}; rename one of them or convert it on its own",
                    input.display(),
                    output.display(),
                    other.display()
                );
                return 2;
            }
            if output.exists() && !force {
                println!("skip  {} (output exists; use --force)", input.display());
                return 1;
            }
            let result = if omit_image_descriptions {
                on_worker(input, || plain::export(input, output, plain::ImageDescriptions::Omit))
            } else {
                convert_file(input, output, &opts)
            };
            match result {
                Ok(summary) => {
                    println!("ok    {} ({})", input.display(), summary);
                    0
                }
                Err(e) => {
                    eprintln!("FAIL  {}: {e:#}", input.display());
                    // A half-written output would be skipped as "exists"
                    // by the next run and so pass for a finished book.
                    let _ = std::fs::remove_file(output);
                    2
                }
            }
        })
        .collect();

    let count = |v: u8| results.iter().filter(|&&r| r == v).count();
    println!(
        "\n{} converted, {} skipped, {} failed in {:.2?}",
        count(0),
        count(1),
        count(2),
        start.elapsed()
    );
    if count(2) > 0 {
        bail!("{} file(s) could not be converted", count(2));
    }
    Ok(())
}
