//! Deterministic, portable manuscript publishing.

use std::{
    fs,
    io::Write,
    path::{Path, PathBuf},
    process::Command,
};

use anyhow::{Context, Result, bail};
use chrono::Utc;
use tempfile::{NamedTempFile, TempDir};
use zip::{CompressionMethod, ZipWriter, write::FileOptions};

use crate::Book;

/// Compile the book's scenes, in their book order, into a portable publication.
///
/// Publications are always placed below `<root>/published`; the title is converted
/// to a filename rather than being used as a path, so book metadata cannot escape
/// the project directory. Supported formats are `md`, `docx`, `epub`, and `pdf`.
pub fn compile(root: &Path, book: &Book, format: &str) -> Result<PathBuf> {
    let format = format.trim().to_ascii_lowercase();
    if !matches!(format.as_str(), "md" | "docx" | "epub" | "pdf") {
        bail!("unsupported publication format `{format}` (expected md, docx, epub, or pdf)");
    }
    if !root.is_dir() {
        bail!("publication root is not a directory: {}", root.display());
    }

    for scene in &book.scenes {
        scene.ensure_publishable()?;
    }
    let manuscript = manuscript(root, book)?;
    let output_dir = root.join("published");
    if output_dir.exists()
        && fs::symlink_metadata(&output_dir)
            .with_context(|| format!("inspect publication directory {}", output_dir.display()))?
            .file_type()
            .is_symlink()
    {
        bail!(
            "refusing to publish through symlinked directory {}",
            output_dir.display()
        );
    }
    fs::create_dir_all(&output_dir)
        .with_context(|| format!("create publication directory {}", output_dir.display()))?;
    let output = available_output(&output_dir, &safe_stem(&book.title), &format);

    match format.as_str() {
        "md" => atomic_bytes(&output_dir, &output, manuscript.markdown.as_bytes()),
        "docx" => atomic_zip(&output_dir, &output, |zip| {
            write_docx(zip, book, &manuscript)
        }),
        "epub" => atomic_zip(&output_dir, &output, |zip| {
            write_epub(zip, book, &manuscript)
        }),
        "pdf" => write_pdf(&output_dir, &output, book, &manuscript),
        _ => unreachable!(),
    }?;
    Ok(output)
}

struct Manuscript {
    markdown: String,
    front_matter: String,
    chapters: Vec<Chapter>,
}

struct Chapter {
    chapter: String,
    title: String,
    body: String,
}

fn manuscript(root: &Path, book: &Book) -> Result<Manuscript> {
    let mut markdown = format!("# {}\n\n", book.title.trim());
    if !book.author.trim().is_empty() {
        markdown.push_str(&format!("*{}*\n\n", book.author.trim()));
    }
    if !book.front_matter.trim().is_empty() {
        markdown.push_str(book.front_matter.trim());
        markdown.push_str("\n\n");
    }

    let mut chapters = Vec::new();
    let mut current_chapter = String::new();
    for scene in &book.scenes {
        let text = scene
            .read(root)
            .with_context(|| format!("read scene `{}`", scene.id))?;
        let chapter = scene.chapter.trim();
        if book.headings && !chapter.is_empty() && chapter != current_chapter {
            markdown.push_str(&format!("## {chapter}\n\n"));
            current_chapter.clear();
            current_chapter.push_str(chapter);
        }
        if book.headings && !scene.title.trim().is_empty() {
            markdown.push_str(&format!("### {}\n\n", scene.title.trim()));
        }
        // Do not normalise scene prose: it is already portable Markdown and its
        // punctuation, emphasis, line endings, and intentional scene whitespace
        // belong to the author.
        markdown.push_str(&text);
        if !text.ends_with('\n') {
            markdown.push('\n');
        }
        markdown.push_str("\n\n");

        let title = if !scene.title.trim().is_empty() {
            scene.title.trim().to_owned()
        } else if !chapter.is_empty() {
            chapter.to_owned()
        } else {
            format!("Scene {}", chapters.len() + 1)
        };
        chapters.push(Chapter {
            chapter: chapter.to_owned(),
            title,
            body: text,
        });
    }
    Ok(Manuscript {
        markdown,
        front_matter: book.front_matter.trim().to_owned(),
        chapters,
    })
}

fn available_output(directory: &Path, stem: &str, extension: &str) -> PathBuf {
    let initial = directory.join(format!("{stem}.{extension}"));
    if !initial.exists() {
        return initial;
    }
    for number in 2usize.. {
        let candidate = directory.join(format!("{stem}-{number}.{extension}"));
        if !candidate.exists() {
            return candidate;
        }
    }
    unreachable!("unbounded usize range always yields a vacant publication name")
}

fn atomic_bytes(dir: &Path, output: &Path, bytes: &[u8]) -> Result<()> {
    let mut temporary = NamedTempFile::new_in(dir).context("create temporary publication")?;
    temporary.write_all(bytes).context("write publication")?;
    temporary.flush().context("flush publication")?;
    temporary
        .persist_noclobber(output)
        .map_err(|error| error.error)
        .with_context(|| format!("install publication {}", output.display()))?;
    Ok(())
}

fn atomic_zip<F>(dir: &Path, output: &Path, write: F) -> Result<()>
where
    F: FnOnce(&mut ZipWriter<fs::File>) -> Result<()>,
{
    let temporary = NamedTempFile::new_in(dir).context("create temporary publication")?;
    let file = temporary.reopen().context("open temporary publication")?;
    let mut zip = ZipWriter::new(file);
    write(&mut zip)?;
    zip.finish().context("finish publication archive")?;
    temporary
        .persist_noclobber(output)
        .map_err(|error| error.error)
        .with_context(|| format!("install publication {}", output.display()))?;
    Ok(())
}

fn write_docx(zip: &mut ZipWriter<fs::File>, book: &Book, manuscript: &Manuscript) -> Result<()> {
    zip_entry(
        zip,
        "[Content_Types].xml",
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/><Default Extension="xml" ContentType="application/xml"/><Override PartName="/word/document.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml"/><Override PartName="/word/styles.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.styles+xml"/><Override PartName="/docProps/core.xml" ContentType="application/vnd.openxmlformats-package.core-properties+xml"/><Override PartName="/docProps/app.xml" ContentType="application/vnd.openxmlformats-officedocument.extended-properties+xml"/></Types>"#,
    )?;
    zip_entry(
        zip,
        "_rels/.rels",
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="word/document.xml"/><Relationship Id="rId2" Type="http://schemas.openxmlformats.org/package/2006/relationships/metadata/core-properties" Target="docProps/core.xml"/><Relationship Id="rId3" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/extended-properties" Target="docProps/app.xml"/></Relationships>"#,
    )?;
    zip_entry(
        zip,
        "word/_rels/document.xml.rels",
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/styles" Target="styles.xml"/></Relationships>"#,
    )?;
    zip_entry(
        zip,
        "word/styles.xml",
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><w:styles xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:style w:type="paragraph" w:default="1" w:styleId="Normal"><w:name w:val="Normal"/></w:style><w:style w:type="paragraph" w:styleId="Title"><w:name w:val="Title"/><w:basedOn w:val="Normal"/><w:rPr><w:b/><w:sz w:val="40"/></w:rPr></w:style><w:style w:type="paragraph" w:styleId="Heading1"><w:name w:val="heading 1"/><w:basedOn w:val="Normal"/><w:rPr><w:b/><w:sz w:val="32"/></w:rPr></w:style><w:style w:type="paragraph" w:styleId="Heading2"><w:name w:val="heading 2"/><w:basedOn w:val="Normal"/><w:rPr><w:b/><w:sz w:val="28"/></w:rPr></w:style></w:styles>"#,
    )?;
    let now = Utc::now().format("%Y-%m-%dT%H:%M:%SZ");
    zip_entry(
        zip,
        "docProps/core.xml",
        &format!(
            r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><cp:coreProperties xmlns:cp="http://schemas.openxmlformats.org/package/2006/metadata/core-properties" xmlns:dc="http://purl.org/dc/elements/1.1/" xmlns:dcterms="http://purl.org/dc/terms/" xmlns:xsi="http://www.w3.org/2001/XMLSchema-instance"><dc:title>{}</dc:title><dc:creator>{}</dc:creator><dcterms:created xsi:type="dcterms:W3CDTF">{now}</dcterms:created></cp:coreProperties>"#,
            xml(&book.title),
            xml(&book.author)
        ),
    )?;
    zip_entry(
        zip,
        "docProps/app.xml",
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><Properties xmlns="http://schemas.openxmlformats.org/officeDocument/2006/extended-properties"><Application>qt-novel</Application></Properties>"#,
    )?;

    let mut document = String::from(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body>"#,
    );
    word_paragraph(&mut document, &book.title, Some("Title"));
    if !book.author.trim().is_empty() {
        word_paragraph(&mut document, &book.author, None);
    }
    let mut first_body_line = 2; // title and its following blank line
    if !book.author.trim().is_empty() {
        first_body_line += 2;
    }
    for line in manuscript.markdown.lines().skip(first_body_line) {
        let (style, text) = if let Some(text) = line.strip_prefix("## ") {
            (Some("Heading1"), std::borrow::Cow::Borrowed(text))
        } else if let Some(text) = line.strip_prefix("### ") {
            (Some("Heading2"), std::borrow::Cow::Borrowed(text))
        } else {
            (None, std::borrow::Cow::Borrowed(line))
        };
        word_markdown_paragraph(&mut document, text.as_ref(), style);
    }
    document.push_str(
        "<w:sectPr><w:pgSz w:w=\"12240\" w:h=\"15840\"/></w:sectPr></w:body></w:document>",
    );
    zip_entry(zip, "word/document.xml", &document)
}

fn write_epub(zip: &mut ZipWriter<fs::File>, book: &Book, manuscript: &Manuscript) -> Result<()> {
    // EPUB requires this entry to be the first one and to be stored, not compressed.
    zip_entry(zip, "mimetype", "application/epub+zip")?;
    zip_entry(
        zip,
        "META-INF/container.xml",
        r#"<?xml version="1.0" encoding="UTF-8"?><container version="1.0" xmlns="urn:oasis:names:tc:opendocument:xmlns:container"><rootfiles><rootfile full-path="OEBPS/content.opf" media-type="application/oebps-package+xml"/></rootfiles></container>"#,
    )?;
    let mut manifest = String::from(
        "<item id=\"nav\" href=\"nav.xhtml\" media-type=\"application/xhtml+xml\" properties=\"nav\"/>",
    );
    manifest.push_str(
        "<item id=\"front\" href=\"text/front.xhtml\" media-type=\"application/xhtml+xml\"/>",
    );
    let mut spine = String::from("<itemref idref=\"front\"/>");
    let mut nav = String::from("<li><a href=\"text/front.xhtml\">Title page</a></li>");
    let front = xhtml(
        &book.title,
        "",
        &format!("{}\n\n{}", book.author.trim(), manuscript.front_matter),
        true,
    );
    zip_entry(zip, "OEBPS/text/front.xhtml", &front)?;
    for (index, chapter) in manuscript.chapters.iter().enumerate() {
        let id = format!("chapter{}", index + 1);
        let href = format!("text/{id}.xhtml");
        manifest.push_str(&format!(
            "<item id=\"{id}\" href=\"{href}\" media-type=\"application/xhtml+xml\"/>"
        ));
        spine.push_str(&format!("<itemref idref=\"{id}\"/>"));
        let nav_title = if chapter.chapter.is_empty() {
            chapter.title.clone()
        } else {
            format!("{}: {}", chapter.chapter, chapter.title)
        };
        nav.push_str(&format!(
            "<li><a href=\"{href}\">{}</a></li>",
            xml(&nav_title)
        ));
        let chapter_xhtml = xhtml(
            &chapter.title,
            &chapter.chapter,
            &chapter.body,
            book.headings,
        );
        zip_entry(zip, &format!("OEBPS/{href}"), &chapter_xhtml)?;
    }
    let modified = Utc::now().format("%Y-%m-%dT%H:%M:%SZ");
    zip_entry(
        zip,
        "OEBPS/content.opf",
        &format!(
            r#"<?xml version="1.0" encoding="UTF-8"?><package xmlns="http://www.idpf.org/2007/opf" version="3.0" unique-identifier="book-id" xml:lang="en"><metadata xmlns:dc="http://purl.org/dc/elements/1.1/"><dc:identifier id="book-id">urn:qt-novel:{}</dc:identifier><dc:title>{}</dc:title><dc:creator>{}</dc:creator><dc:language>en</dc:language><meta property="dcterms:modified">{modified}</meta></metadata><manifest>{manifest}</manifest><spine>{spine}</spine></package>"#,
            epub_id(book),
            xml(&book.title),
            xml(&book.author)
        ),
    )?;
    zip_entry(
        zip,
        "OEBPS/nav.xhtml",
        &format!(
            r#"<?xml version="1.0" encoding="UTF-8"?><!DOCTYPE html><html xmlns="http://www.w3.org/1999/xhtml"><head><title>Contents</title></head><body><nav epub:type="toc" xmlns:epub="http://www.idpf.org/2007/ops"><h1>Contents</h1><ol>{nav}</ol></nav></body></html>"#
        ),
    )
}

fn libreoffice() -> Result<Command> {
    #[cfg(windows)]
    {
        // soffice.com is the console launcher. Resolve it explicitly because
        // Windows does not infer the .com extension for Command::new.
        let installed = ["ProgramFiles", "ProgramW6432", "ProgramFiles(x86)"]
            .into_iter()
            .filter_map(std::env::var_os)
            .map(|base| PathBuf::from(base).join("LibreOffice/program"));
        let path = std::env::var_os("PATH").unwrap_or_default();
        for dir in installed
            .chain(std::env::split_paths(&path))
            .filter(|p| p.is_absolute())
        {
            for name in ["soffice.com", "soffice.exe", "libreoffice.exe"] {
                let exe = dir.join(name);
                if exe.is_file() {
                    return Ok(Command::new(exe));
                }
            }
        }
        bail!("Install LibreOffice or put its program folder on PATH for PDF export");
    }
    #[cfg(target_os = "macos")]
    {
        let exe = Path::new("/Applications/LibreOffice.app/Contents/MacOS/soffice");
        if exe.is_file() {
            return Ok(Command::new(exe));
        }
    }
    #[cfg(not(windows))]
    Ok(Command::new("libreoffice"))
}

fn profile_argument(profile: &Path) -> Result<String> {
    let absolute = std::path::absolute(profile)?;
    let url = url::Url::from_file_path(absolute)
        .map_err(|()| anyhow::anyhow!("cannot encode the PDF profile directory"))?;
    Ok(format!("-env:UserInstallation={url}"))
}

fn write_pdf(dir: &Path, output: &Path, book: &Book, manuscript: &Manuscript) -> Result<()> {
    let work = TempDir::new_in(dir).context("create temporary PDF directory")?;
    let profile = work.path().join("libreoffice-profile");
    fs::create_dir(&profile).context("create isolated LibreOffice profile")?;
    let input = work.path().join("manuscript.docx");
    atomic_zip(work.path(), &input, |zip| write_docx(zip, book, manuscript))?;
    let status = libreoffice()?
        .arg("--headless")
        // A per-export profile avoids locks, prompts, and changes to the user's
        // desktop LibreOffice configuration.
        .arg(profile_argument(&profile)?)
        .arg("--convert-to")
        .arg("pdf")
        .arg("--outdir")
        .arg(work.path())
        .arg(&input)
        .status()
        .context("run LibreOffice for PDF publication")?;
    if !status.success() {
        bail!("LibreOffice failed to produce a PDF (status {status})");
    }
    let pdf = work.path().join("manuscript.pdf");
    let bytes = fs::read(&pdf).with_context(|| "LibreOffice did not create manuscript.pdf")?;
    if !bytes.starts_with(b"%PDF-") || !bytes.trim_ascii_end().ends_with(b"%%EOF") {
        bail!("LibreOffice did not produce a PDF document");
    }
    atomic_bytes(dir, output, &bytes)
}

fn zip_entry(zip: &mut ZipWriter<fs::File>, name: &str, contents: &str) -> Result<()> {
    zip.start_file(
        name,
        FileOptions::default().compression_method(CompressionMethod::Stored),
    )
    .with_context(|| format!("start archive entry `{name}`"))?;
    zip.write_all(contents.as_bytes())
        .with_context(|| format!("write archive entry `{name}`"))?;
    Ok(())
}

fn word_paragraph(output: &mut String, text: &str, style: Option<&str>) {
    output.push_str("<w:p>");
    if let Some(style) = style {
        output.push_str(&format!("<w:pPr><w:pStyle w:val=\"{style}\"/></w:pPr>"));
    }
    output.push_str("<w:r><w:t xml:space=\"preserve\">");
    output.push_str(&xml(text));
    output.push_str("</w:t></w:r></w:p>");
}

fn word_markdown_paragraph(output: &mut String, text: &str, style: Option<&str>) {
    output.push_str("<w:p>");
    if let Some(style) = style {
        output.push_str(&format!("<w:pPr><w:pStyle w:val=\"{style}\"/></w:pPr>"));
    }
    for (text, bold, italic) in markdown_runs(text) {
        output.push_str("<w:r>");
        if bold || italic {
            output.push_str("<w:rPr>");
            if bold {
                output.push_str("<w:b/>");
            }
            if italic {
                output.push_str("<w:i/>");
            }
            output.push_str("</w:rPr>");
        }
        output.push_str("<w:t xml:space=\"preserve\">");
        output.push_str(&xml(&text));
        output.push_str("</w:t></w:r>");
    }
    output.push_str("</w:p>");
}

fn xhtml(title: &str, chapter: &str, markdown: &str, include_heading: bool) -> String {
    let mut body = if include_heading {
        let chapter = if chapter.is_empty() {
            String::new()
        } else {
            format!("<h2>{}</h2>", xml(chapter))
        };
        format!("{chapter}<h1>{}</h1>", xml(title))
    } else {
        String::new()
    };
    body.push_str(&prose_html(markdown));
    format!(
        r#"<?xml version="1.0" encoding="UTF-8"?><!DOCTYPE html><html xmlns="http://www.w3.org/1999/xhtml"><head><title>{}</title></head><body>{body}</body></html>"#,
        xml(title)
    )
}

pub(crate) fn prose_html(markdown: &str) -> String {
    let mut body = String::new();
    for paragraph in markdown.split("\n\n") {
        if paragraph.trim().is_empty() {
            continue;
        }
        if matches!(paragraph.trim(), "---" | "***" | "___") {
            body.push_str("<hr/>");
        } else {
            body.push_str(&format!("<p>{}</p>", xhtml_inline(paragraph)));
        }
    }
    body
}

fn markdown_runs(text: &str) -> Vec<(String, bool, bool)> {
    let mut runs = Vec::new();
    let mut buffer = String::new();
    let (mut bold, mut italic) = (false, false);
    let mut rest = text;
    while !rest.is_empty() {
        let (marker, is_bold) = if rest.starts_with("**") {
            ("**", true)
        } else if rest.starts_with("__") {
            ("__", true)
        } else if rest.starts_with('*') {
            ("*", false)
        } else if rest.starts_with('_') {
            ("_", false)
        } else {
            ("", false)
        };
        let closes_open_run = (is_bold && bold) || (!is_bold && italic);
        if !marker.is_empty() && (closes_open_run || rest[marker.len()..].contains(marker)) {
            if !buffer.is_empty() {
                runs.push((std::mem::take(&mut buffer), bold, italic));
            }
            if is_bold {
                bold = !bold;
            } else {
                italic = !italic;
            }
            rest = &rest[marker.len()..];
        } else {
            let character = rest.chars().next().expect("non-empty string has character");
            buffer.push(character);
            rest = &rest[character.len_utf8()..];
        }
    }
    if !buffer.is_empty() {
        runs.push((buffer, bold, italic));
    }
    runs
}

fn xhtml_inline(text: &str) -> String {
    markdown_runs(text)
        .into_iter()
        .map(|(text, bold, italic)| {
            let escaped = xml(&text).replace('\n', "<br/>");
            match (bold, italic) {
                (true, true) => format!("<strong><em>{escaped}</em></strong>"),
                (true, false) => format!("<strong>{escaped}</strong>"),
                (false, true) => format!("<em>{escaped}</em>"),
                (false, false) => escaped,
            }
        })
        .collect()
}

pub(crate) fn xml(value: &str) -> String {
    value
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&apos;")
}

fn safe_stem(title: &str) -> String {
    let mut stem = String::new();
    let mut previous_dash = false;
    for character in title.trim().chars() {
        if character.is_ascii_alphanumeric() {
            stem.push(character.to_ascii_lowercase());
            previous_dash = false;
        } else if !previous_dash {
            stem.push('-');
            previous_dash = true;
        }
    }
    let stem = stem.trim_matches('-');
    if stem.is_empty() {
        "manuscript".into()
    } else {
        stem.into()
    }
}

fn epub_id(book: &Book) -> String {
    let mut id = safe_stem(&format!("{}-{}", book.title, book.author));
    if id.len() > 64 {
        id.truncate(64);
    }
    id
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Read;

    #[test]
    fn publication_stems_are_portable_and_cannot_escape_a_directory() {
        assert_eq!(safe_stem("../My: Novel?"), "my-novel");
        assert_eq!(safe_stem("  "), "manuscript");
    }

    #[test]
    fn docx_is_a_readable_openxml_archive() {
        let temporary = tempfile::NamedTempFile::new().unwrap();
        let file = temporary.reopen().unwrap();
        let mut writer = ZipWriter::new(file);
        let manuscript = Manuscript {
            markdown: "# Book\n\n*Writer*\n\nBody\n".into(),
            front_matter: String::new(),
            chapters: vec![],
        };
        let book = crate::Book {
            title: "Book".into(),
            author: "Writer".into(),
            ..Default::default()
        };
        write_docx(&mut writer, &book, &manuscript).unwrap();
        writer.finish().unwrap();
        let mut archive = zip::ZipArchive::new(temporary.reopen().unwrap()).unwrap();
        let mut document = String::new();
        archive
            .by_name("word/document.xml")
            .unwrap()
            .read_to_string(&mut document)
            .unwrap();
        assert!(document.contains("Body"));
    }

    #[test]
    fn existing_publications_are_not_replaced() {
        let directory = tempfile::tempdir().unwrap();
        fs::write(directory.path().join("my-book.md"), "first").unwrap();
        assert_eq!(
            available_output(directory.path(), "my-book", "md"),
            directory.path().join("my-book-2.md")
        );
    }

    #[test]
    fn markdown_preserves_scene_order_and_adds_plain_scene_headings() {
        let directory = tempfile::tempdir().unwrap();
        fs::create_dir(directory.path().join("manuscript")).unwrap();
        fs::write(directory.path().join("manuscript/one.md"), "First prose").unwrap();
        fs::write(directory.path().join("manuscript/two.md"), "Second prose").unwrap();
        let book = crate::Book {
            title: "Book".into(),
            scenes: vec![
                crate::Scene {
                    id: "one".into(),
                    title: "First".into(),
                    ..Default::default()
                },
                crate::Scene {
                    id: "two".into(),
                    title: "Second".into(),
                    ..Default::default()
                },
            ],
            ..Default::default()
        };
        let output = compile(directory.path(), &book, "md").unwrap();
        let text = fs::read_to_string(output).unwrap();
        assert!(text.contains("### First\n\nFirst prose"));
        assert!(text.find("First prose").unwrap() < text.find("Second prose").unwrap());
    }

    fn sample_book(root: &Path) -> crate::Book {
        fs::create_dir(root.join("manuscript")).unwrap();
        fs::write(
            root.join("manuscript/one.md"),
            "Plain **bold** and *italic*.\n\n---",
        )
        .unwrap();
        fs::write(
            root.join("manuscript/two.md"),
            "Second scene; punctuation: [ok]!",
        )
        .unwrap();
        crate::Book {
            title: "A & B".into(),
            author: "Writer".into(),
            front_matter: "An *epigraph*.".into(),
            scenes: vec![
                crate::Scene {
                    id: "one".into(),
                    title: "Arrival".into(),
                    chapter: "Part One".into(),
                    ..Default::default()
                },
                crate::Scene {
                    id: "two".into(),
                    title: "Departure".into(),
                    chapter: "Part One".into(),
                    ..Default::default()
                },
            ],
            ..Default::default()
        }
    }

    #[test]
    fn rejected_drafts_are_blocked_before_creating_any_publication() {
        let directory = tempfile::tempdir().unwrap();
        let root = directory.path();
        let mut book = sample_book(root);
        book.scenes[1].status = "  REJECTED ".into();
        for format in ["md", "docx", "epub", "pdf"] {
            let error = compile(root, &book, format).unwrap_err();
            assert!(error.to_string().contains("rejected scene `two`"));
        }
        assert!(!root.join("published").exists());
    }

    #[test]
    fn end_to_end_markdown_docx_and_epub_are_portable() {
        let directory = tempfile::tempdir().unwrap();
        let book = sample_book(directory.path());
        let markdown = compile(directory.path(), &book, "md").unwrap();
        let markdown = fs::read_to_string(markdown).unwrap();
        assert!(markdown.contains("**bold** and *italic*"));
        assert!(markdown.contains("---"));

        let docx = compile(directory.path(), &book, "docx").unwrap();
        let mut docx = zip::ZipArchive::new(fs::File::open(docx).unwrap()).unwrap();
        let mut document = String::new();
        docx.by_name("word/document.xml")
            .unwrap()
            .read_to_string(&mut document)
            .unwrap();
        assert!(document.contains("<w:b/>"));
        assert!(document.contains("<w:i/>"));

        let epub = compile(directory.path(), &book, "epub").unwrap();
        let mut epub = zip::ZipArchive::new(fs::File::open(epub).unwrap()).unwrap();
        let mut package = String::new();
        epub.by_name("OEBPS/content.opf")
            .unwrap()
            .read_to_string(&mut package)
            .unwrap();
        assert!(package.contains("<dc:language>en</dc:language>"));
        let mut scene = String::new();
        epub.by_name("OEBPS/text/chapter1.xhtml")
            .unwrap()
            .read_to_string(&mut scene)
            .unwrap();
        assert!(scene.contains("Part One"));
        assert!(scene.contains("<strong>bold</strong>"));
        assert!(scene.contains("<em>italic</em>"));
        assert!(scene.contains("<hr/>"));
    }

    #[test]
    fn pdf_profile_url_round_trips_a_relative_path_with_reserved_characters() -> Result<()> {
        let path = Path::new("draft #1 %20 café").join("profile");
        let arg = profile_argument(&path)?;
        let uri = url::Url::parse(arg.strip_prefix("-env:UserInstallation=").unwrap())?;
        assert!(uri.fragment().is_none());
        assert!(uri.query().is_none());
        assert_eq!(uri.to_file_path().unwrap(), std::path::absolute(path)?);
        Ok(())
    }

    #[test]
    #[ignore = "requires a locally installed LibreOffice binary"]
    fn end_to_end_pdf_with_libreoffice() {
        let scratch = tempfile::tempdir().unwrap();
        let project = scratch.path().join("child project % # café");
        fs::create_dir_all(&project).unwrap();
        let book = sample_book(&project);
        let pdf = compile(&project, &book, "pdf").unwrap();
        let bytes = fs::read(&pdf).unwrap();
        assert!(bytes.starts_with(b"%PDF-"));
        assert!(bytes.len() > 4);
        let published = project.join("published");
        for entry in fs::read_dir(&published).unwrap() {
            assert!(
                entry.unwrap().path().is_file(),
                "unexpected publication temp directory"
            );
        }
        let children = fs::read_dir(scratch.path())
            .unwrap()
            .map(|entry| entry.unwrap().file_name())
            .collect::<Vec<_>>();
        assert_eq!(
            children,
            vec![std::ffi::OsString::from("child project % # café")]
        );
    }

    #[cfg(unix)]
    #[test]
    fn refuses_a_symlinked_publication_directory() {
        let directory = tempfile::tempdir().unwrap();
        let outside = tempfile::tempdir().unwrap();
        std::os::unix::fs::symlink(outside.path(), directory.path().join("published")).unwrap();
        let book = crate::Book {
            title: "Book".into(),
            ..Default::default()
        };
        assert!(compile(directory.path(), &book, "md").is_err());
    }
}
