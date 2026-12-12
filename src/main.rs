use anyhow::{bail, Context, Result};
use bookconv::{convert_file, epub::Book, md2epub::Options, Format};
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
    /// Convert one file (EPUB to Markdown, or Markdown to EPUB)
    Convert {
        input: PathBuf,
        output: PathBuf,
        /// Book title (Markdown to EPUB only)
        #[arg(long)]
        title: Option<String>,
        /// Author name (Markdown to EPUB only)
        #[arg(long)]
        author: Option<String>,
        /// Language code such as en or hi (Markdown to EPUB only)
        #[arg(long)]
        lang: Option<String>,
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
    },
    /// Show metadata for an EPUB
    Info { file: PathBuf },
}

#[derive(Clone, Copy, ValueEnum)]
enum Target {
    Epub,
    Md,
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
        } => {
            let start = Instant::now();
            let opts = Options {
                title,
                author,
                language: lang,
            };
            let summary = convert_file(&input, &output, &opts)?;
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
        } => batch(&dir, to, out.as_deref(), force),
    }
}

fn info(file: &Path) -> Result<()> {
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
    println!("Identifier: {}", book.identifier.clone().unwrap_or_else(dash));
    println!("EPUB:       {}", book.version.clone().unwrap_or_else(dash));
    println!("Chapters:   {}", book.spine.len());
    println!("Images:     {}", book.image_count());
    println!("Size:       {:.1} KB", size as f64 / 1024.0);
    Ok(())
}

fn collect(dir: &Path, want: Format, found: &mut Vec<PathBuf>) -> Result<()> {
    for entry in
        std::fs::read_dir(dir).with_context(|| format!("cannot read folder {}", dir.display()))?
    {
        let path = entry?.path();
        if path.is_dir() {
            collect(&path, want, found)?;
        } else if Format::from_path(&path) == Some(want) {
            found.push(path);
        }
    }
    Ok(())
}

fn batch(dir: &Path, to: Target, out: Option<&Path>, force: bool) -> Result<()> {
    let (source, target) = match to {
        Target::Epub => (Format::Markdown, Format::Epub),
        Target::Md => (Format::Epub, Format::Markdown),
    };
    let mut files = Vec::new();
    collect(dir, source, &mut files)?;
    files.sort();
    if files.is_empty() {
        bail!(
            "no .{} files found under {}",
            source.extension(),
            dir.display()
        );
    }
    if let Some(o) = out {
        std::fs::create_dir_all(o).with_context(|| format!("cannot create {}", o.display()))?;
    }

    let start = Instant::now();
    let opts = Options::default();
    // 0 = converted, 1 = skipped, 2 = failed
    let results: Vec<u8> = files
        .par_iter()
        .map(|input| {
            let name = input.with_extension(target.extension());
            let output = match out {
                Some(o) => o.join(name.file_name().unwrap_or_default()),
                None => name,
            };
            if output.exists() && !force {
                println!("skip  {} (output exists; use --force)", input.display());
                return 1;
            }
            match convert_file(input, &output, &opts) {
                Ok(summary) => {
                    println!("ok    {} ({})", input.display(), summary);
                    0
                }
                Err(e) => {
                    eprintln!("FAIL  {}: {e:#}", input.display());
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
