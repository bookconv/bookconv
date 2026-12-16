use anyhow::{bail, Context, Result};
use bookconv::{
    cbz, check, convert_file, docx, epub::Book, fb2, htmlbook, md2epub::Options, mobi, plain, report, util::name_key, Format,
};
use clap::{Parser, Subcommand, ValueEnum};
use rayon::prelude::*;
use std::collections::{HashMap, HashSet};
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
        /// Read the result back and list what was kept and what was lost
        #[arg(long, value_enum, num_args = 0..=1, require_equals = true, default_missing_value = "text")]
        report: Option<Style>,
    },
    /// Convert every matching file under a folder, in parallel
    Batch {
        dir: PathBuf,
        /// Target format
        #[arg(long, value_enum)]
        to: Target,
        /// Write results here, keeping the folder structure, instead of next to each source file
        #[arg(long)]
        out: Option<PathBuf>,
        /// Overwrite outputs that already exist
        #[arg(long)]
        force: bool,
        /// Exclude image alternative text when converting to TXT
        #[arg(long)]
        omit_image_descriptions: bool,
    },
    /// Find broken pictures, missing files, and dead links in EPUB books
    Check {
        /// EPUB or KEPUB files, or folders to search for them
        #[arg(required = true)]
        paths: Vec<PathBuf>,
        /// Print machine-readable JSON
        #[arg(long)]
        json: bool,
        /// Also fail when there are only warnings
        #[arg(long)]
        strict: bool,
    },
    /// Show metadata for an ebook or manuscript
    Info { file: PathBuf },
}

#[derive(Clone, Copy, PartialEq, Eq, ValueEnum)]
enum Style {
    Text,
    Json,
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

const STACK_SIZE: usize = 64 << 20;

fn main() {
    let cli = Cli::parse();
    // Books are trees, and some of the code that walks them is recursive. The
    // default stacks (1 MiB for the main thread on Windows) are too small for a
    // badly nested book.
    let result = if cfg!(target_os = "wasi") {
        let _ = tempfile::env::override_temp_dir(Path::new("/tmp"));
        run(cli)
    } else {
        std::thread::Builder::new()
            .stack_size(STACK_SIZE)
            .spawn(move || run(cli))
            .context("cannot start the conversion thread")
            .and_then(|worker| worker.join().unwrap_or_else(|_| std::process::exit(101)))
    };
    if let Err(e) = result {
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
            report,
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
                plain::export(&input, &output, plain::ImageDescriptions::Omit)?
            } else {
                convert_file(&input, &output, &opts)?
            };
            let summary = format!(
                "{} -> {}  ({}, {:.0?})",
                input.display(),
                output.display(),
                summary,
                start.elapsed()
            );
            // JSON output must stay readable by another program.
            if report == Some(Style::Json) {
                eprintln!("{summary}");
            } else {
                println!("{summary}");
            }
            match report {
                Some(style) => print_report(&input, &output, style),
                None => Ok(()),
            }
        }
        Cmd::Check { paths, json, strict } => check_books(&paths, json, strict),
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

/// Show what a finished conversion kept.
fn print_report(input: &Path, output: &Path, style: Style) -> Result<()> {
    let lines = report::compare(input, output).context("the book was converted, but the report failed")?;
    let from_epub = matches!(Format::from_path(input), Some(Format::Epub | Format::Kepub));
    let epub = matches!(Format::from_path(output), Some(Format::Epub | Format::Kepub));
    let problems = if epub { check::check(output)? } else { Vec::new() };
    if style == Style::Json {
        let items: Vec<_> = lines
            .iter()
            .map(|line| {
                serde_json::json!({
                    "kind": line.kind,
                    "original": from_epub.then_some(line.original),
                    "kept": line.kept,
                    "lost_examples": line.lost,
                })
            })
            .collect();
        let value = serde_json::json!({
            "input": input.to_string_lossy(),
            "output": output.to_string_lossy(),
            "items": items,
            "problems": epub.then(|| problems_json(&problems)),
        });
        println!("{}", serde_json::to_string_pretty(&value)?);
        return Ok(());
    }
    if from_epub {
        println!("\n{:<32} {:>9} {:>9}", "", "Original", "Kept");
        for line in &lines {
            let share = match line.original - line.kept {
                0 => String::new(),
                // Never round a loss up to 100%.
                lost => format!("  {:.1}%, {lost} lost", (line.kept as f64 / line.original as f64 * 1000.0).floor() / 10.0),
            };
            println!("{:<32} {:>9} {:>9}{share}", line.kind, line.original, line.kept);
        }
        for line in lines.iter().filter(|line| !line.lost.is_empty()) {
            println!("\nLost from \"{}\", for example:", line.kind);
            for example in &line.lost {
                println!("  {example}");
            }
        }
        if !epub {
            println!("\nMeasured by reading {} back, so a loss can come from either step.", output.display());
        }
    } else {
        // There is no independent count of the source, so do not claim one.
        println!("\n{:<32} {:>9}", "", "In result");
        for line in &lines {
            println!("{:<32} {:>9}", line.kind, line.kept);
        }
    }
    if epub {
        println!();
        print_problems(output, &problems);
    }
    Ok(())
}

fn problems_json(problems: &[check::Problem]) -> serde_json::Value {
    problems
        .iter()
        .map(|problem| {
            serde_json::json!({
                "severity": problem.severity.label(),
                "code": problem.code,
                "file": problem.file,
                "message": problem.message,
            })
        })
        .collect()
}

fn count_of(problems: &[check::Problem], severity: check::Severity) -> usize {
    problems.iter().filter(|problem| problem.severity == severity).count()
}

fn print_problems(path: &Path, problems: &[check::Problem]) {
    const SHOWN: usize = 10;
    if problems.is_empty() {
        println!("{}: no problems found", path.display());
        return;
    }
    println!(
        "{}: {} errors, {} warnings",
        path.display(),
        count_of(problems, check::Severity::Error),
        count_of(problems, check::Severity::Warning)
    );
    let mut seen: HashMap<&str, usize> = HashMap::new();
    for problem in problems {
        let count = seen.entry(problem.code).or_default();
        *count += 1;
        if *count <= SHOWN {
            let place = if problem.file.is_empty() { String::new() } else { format!("{}: ", problem.file) };
            println!("  {:<7} {:<18} {place}{}", problem.severity.label(), problem.code, problem.message);
        }
    }
    let mut more: Vec<_> = seen.into_iter().filter(|&(_, count)| count > SHOWN).collect();
    more.sort();
    for (code, count) in more {
        println!("  and {} more {code}", count - SHOWN);
    }
}

fn check_books(paths: &[PathBuf], json: bool, strict: bool) -> Result<()> {
    let mut files = Vec::new();
    for path in paths {
        if path.is_dir() {
            let mut found = Vec::new();
            collect(path, &[Format::Epub, Format::Kepub], &mut found)?;
            found.sort();
            files.extend(found);
        } else if matches!(Format::from_path(path), Some(Format::Epub | Format::Kepub)) {
            files.push(path.clone());
        } else {
            bail!("{} is not an EPUB or KEPUB file", path.display());
        }
    }
    if files.is_empty() {
        bail!("no EPUB files found");
    }
    let results = in_parallel(&files, |path| isolated(|| check::check(path)))?;
    let mut failed = 0;
    let mut books = Vec::new();
    for (path, result) in files.iter().zip(results) {
        let problems = match result {
            Ok(problems) => problems,
            Err(error) => {
                eprintln!("FAIL  {}: {error:#}", path.display());
                failed += 1;
                continue;
            }
        };
        failed += usize::from(count_of(&problems, check::Severity::Error) > 0 || strict && !problems.is_empty());
        if json {
            books.push(serde_json::json!({"file": path.to_string_lossy(), "problems": problems_json(&problems)}));
        } else {
            print_problems(path, &problems);
        }
    }
    if json {
        println!("{}", serde_json::to_string_pretty(&books)?);
    }
    if failed > 0 {
        bail!("{failed} of {} book(s) have problems", files.len());
    }
    Ok(())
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
    let format = Format::from_path(file).with_context(|| {
        format!(
            "unsupported input type: {} (supported: .epub, .kepub.epub, .txt, .docx, .fb2, .fb2.zip, .html, .htmlz, .cbz, .mobi, .azw, .azw3, .prc)",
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
        } else if !file_type.is_symlink() && Format::from_path(&path).is_some_and(|f| want.contains(&f)) {
            found.push(path);
        }
    }
    Ok(())
}

/// Choose an output path for every input before any conversion starts.
///
/// With `out`, the folders under `dir` are repeated there, so books that share a
/// file name stay apart. Two formats of one book in the same folder would still
/// meet at one name; the later ones get their source format added, as in
/// `book (mobi).epub`.
fn plan_outputs<'a>(
    dir: &Path,
    inputs: &'a [PathBuf],
    target: &str,
    out: Option<&Path>,
) -> Result<Vec<(&'a Path, PathBuf)>> {
    let key = |path: &Path| name_key(&path.to_string_lossy());
    let mut taken = HashSet::with_capacity(inputs.len());
    let mut jobs = Vec::with_capacity(inputs.len());
    for input in inputs {
        let plain = match out {
            Some(root) => root.join(input.strip_prefix(dir)?).with_extension(target),
            None => input.with_extension(target),
        };
        let mut output = plain.clone();
        let mut attempt = 1;
        while !taken.insert(key(&output)) {
            let stem = input.file_stem().unwrap_or_default().to_string_lossy();
            let format = input.extension().unwrap_or_default().to_string_lossy();
            let number = if attempt == 1 { String::new() } else { format!(" {attempt}") };
            output = plain.with_file_name(format!("{stem} ({format}{number}).{target}"));
            attempt += 1;
        }
        jobs.push((input.as_path(), output));
    }
    Ok(jobs)
}

/// Work on one book of many. A crash in one book must not end the others.
fn isolated<T>(convert: impl FnOnce() -> Result<T>) -> Result<T> {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(convert))
        .unwrap_or_else(|_| bail!("internal error while reading this book; please report it"))
}

/// Run `work` for every item on all processors. A WebAssembly build has one thread.
fn in_parallel<T: Sync, R: Send>(items: &[T], work: impl Fn(&T) -> R + Sync + Send) -> Result<Vec<R>> {
    if cfg!(target_os = "wasi") {
        return Ok(items.iter().map(work).collect());
    }
    let pool = rayon::ThreadPoolBuilder::new()
        .stack_size(STACK_SIZE)
        .build()
        .context("cannot start worker threads")?;
    Ok(pool.install(|| items.par_iter().map(work).collect()))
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
    let jobs = plan_outputs(dir, &files, target, out)?;

    #[derive(Clone, Copy, PartialEq, Eq)]
    enum BatchOutcome {
        Converted,
        Skipped,
        Failed,
    }

    let start = Instant::now();
    let opts = Options::default();
    let results = in_parallel(&jobs, |(input, output)| {
        if output.exists() && !force {
            println!("skip  {} ({} exists; use --force)", input.display(), output.display());
            return BatchOutcome::Skipped;
        }
        let result = isolated(|| {
            if let Some(folder) = output.parent().filter(|folder| !folder.as_os_str().is_empty()) {
                std::fs::create_dir_all(folder)
                    .with_context(|| format!("cannot create {}", folder.display()))?;
            }
            if omit_image_descriptions {
                plain::export(input, output, plain::ImageDescriptions::Omit)
            } else {
                convert_file(input, output, &opts)
            }
        });
        match result {
            Ok(summary) => {
                println!("ok    {} -> {} ({summary})", input.display(), output.display());
                BatchOutcome::Converted
            }
            Err(e) => {
                eprintln!("FAIL  {}: {e:#}", input.display());
                BatchOutcome::Failed
            }
        }
    })?;

    let count = |v: BatchOutcome| results.iter().filter(|&&r| r == v).count();
    println!(
        "\n{} converted, {} skipped, {} failed in {:.2?}",
        count(BatchOutcome::Converted),
        count(BatchOutcome::Skipped),
        count(BatchOutcome::Failed),
        start.elapsed()
    );
    if count(BatchOutcome::Failed) > 0 {
        bail!("{} file(s) could not be converted", count(BatchOutcome::Failed));
    }
    Ok(())
}
