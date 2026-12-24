#[cfg(target_os = "macos")]
use base64::{Engine, prelude::BASE64_STANDARD};
use std::{fs, io, path::Path};

const MAX_TEXT: usize = 60_000;
const MAX_FILE: u64 = 50_000_000;

#[derive(Debug, PartialEq)]
pub enum Content {
    Text(String),
    Jpeg(String),
}

pub fn read(path: &Path, page: usize) -> io::Result<Content> {
    if let Some(text) = text(path)? {
        return Ok(Content::Text(cut(&text, page)));
    }
    picture(path)
}

#[cfg(target_os = "macos")]
fn picture(path: &Path) -> io::Result<Content> {
    // Scans, photos and HEIC files all become one modest JPEG.
    let picture = std::env::temp_dir().join(format!(
        "numo-{}-{:?}.jpg",
        std::process::id(),
        std::thread::current().id()
    ));
    let made = std::process::Command::new("/usr/bin/sips")
        .args(["-s", "format", "jpeg", "-Z", "1568"])
        .arg(path)
        .arg("--out")
        .arg(&picture)
        .output()?;
    let bytes = fs::read(&picture);
    _ = fs::remove_file(&picture);
    match bytes {
        Ok(bytes) if made.status.success() => Ok(Content::Jpeg(BASE64_STANDARD.encode(bytes))),
        _ => Err(cannot_read()),
    }
}

// Pictures and Word files are read with the Mac's own tools, so elsewhere they wait.
#[cfg(not(target_os = "macos"))]
fn picture(_: &Path) -> io::Result<Content> {
    Err(cannot_read())
}

#[cfg(not(target_os = "macos"))]
fn word(_: &Path) -> io::Result<String> {
    Err(cannot_read())
}

fn cannot_read() -> io::Error {
    io::Error::other("Numo can't read this kind of file yet")
}

// None means the file has no text of its own, such as a photo or a scan.
pub fn text(path: &Path) -> io::Result<Option<String>> {
    if fs::metadata(path)?.len() > MAX_FILE {
        return Err(io::Error::other("that file is over 50 MB"));
    }
    let kind = path.extension().unwrap_or_default().to_string_lossy().to_lowercase();
    match kind.as_str() {
        "pdf" => Ok(pdf_text(path).filter(|text| !text.trim().is_empty())),
        "doc" | "docx" | "rtf" | "odt" => word(path).map(Some),
        _ => Ok(decode(fs::read(path)?)),
    }
}

#[cfg(target_os = "macos")]
fn word(path: &Path) -> io::Result<String> {
    let output = std::process::Command::new("/usr/bin/textutil")
        // A crafted document mustn't be able to fetch anything.
        .args(["-convert", "txt", "-stdout", "-noload"])
        .arg(path)
        .output()?;
    if !output.status.success() {
        return Err(io::Error::other("Numo couldn't open that document"));
    }
    Ok(String::from_utf8_lossy(&output.stdout).into_owned())
}

// Plain text in UTF-8, UTF-16 with a byte order mark, or the Windows-1252 older exports use.
pub fn decode(bytes: Vec<u8>) -> Option<String> {
    let text = match String::from_utf8(bytes) {
        Ok(text) => return Some(text).filter(|text| !text.contains('\0')),
        Err(error) => encoding_rs::WINDOWS_1252.decode(error.as_bytes()).0.into_owned(),
    };
    // Anything with other control characters is a photo or some other file that isn't text.
    let plain = |c: char| !c.is_control() || matches!(c, '\t' | '\n' | '\r');
    Some(text).filter(|text| text.chars().all(plain))
}

#[cfg(target_os = "macos")]
fn pdf_text(path: &Path) -> Option<String> {
    use objc2::{AllocAnyThread, rc::autoreleasepool};
    use objc2_foundation::{NSString, NSURL};
    use objc2_pdf_kit::PDFDocument;
    autoreleasepool(|_| {
        let url = NSURL::fileURLWithPath(&NSString::from_str(path.to_str()?));
        let pdf = unsafe { PDFDocument::initWithURL(PDFDocument::alloc(), &url) }?;
        unsafe { pdf.string() }.map(|text| text.to_string())
    })
}

#[cfg(not(target_os = "macos"))]
fn pdf_text(_: &Path) -> Option<String> {
    None
}

fn cut(text: &str, page: usize) -> String {
    let characters: Vec<char> = text.chars().collect();
    let pages = characters.len().div_ceil(MAX_TEXT).max(1);
    let page = page.clamp(1, pages);
    let part: String = characters.iter().skip((page - 1) * MAX_TEXT).take(MAX_TEXT).collect();
    if pages == 1 { part } else { format!("{part}\n\n[Part {page} of {pages}]") }
}

// Ignores line breaks and case, because PDFs wrap text in odd places.
pub fn contains(text: &str, quote: &str) -> bool {
    let squash = |text: &str| text.split_whitespace().collect::<String>().to_lowercase();
    let quote = squash(quote);
    !quote.is_empty() && squash(text).contains(&quote)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::folder::tests::scratch;

    #[test]
    fn reads_text_word_files_and_pictures() {
        let base = scratch("read");
        fs::write(base.join("a.txt"), "Total: USD 120.00").unwrap();
        assert_eq!(
            read(&base.join("a.txt"), 1).unwrap(),
            Content::Text("Total: USD 120.00".into())
        );

        fs::write(base.join("long.txt"), "x".repeat(MAX_TEXT + 5)).unwrap();
        let Content::Text(second) = read(&base.join("long.txt"), 2).unwrap() else { panic!() };
        assert_eq!(second, "xxxxx\n\n[Part 2 of 2]");

        fs::write(base.join("junk.bin"), [0, 159, 146, 150]).unwrap();
        assert!(read(&base.join("junk.bin"), 1).is_err());

        // A bank's Windows-1252 export, and Excel's UTF-16 text.
        fs::write(base.join("konto.csv"), b"Empf\xe4nger;Betrag\n\x80 12,40").unwrap();
        assert_eq!(text(&base.join("konto.csv")).unwrap().unwrap(), "Empfänger;Betrag\n€ 12,40");
        let utf16: Vec<u8> = [0xFF, 0xFE]
            .into_iter()
            .chain("Rent: 950".encode_utf16().flat_map(u16::to_le_bytes))
            .collect();
        fs::write(base.join("notes.txt"), utf16).unwrap();
        assert_eq!(text(&base.join("notes.txt")).unwrap().unwrap(), "Rent: 950");

        if cfg!(target_os = "macos") {
            fs::write(base.join("bill.pdf"), include_bytes!("../tests/bill.pdf")).unwrap();
            let Content::Text(pdf) = read(&base.join("bill.pdf"), 1).unwrap() else { panic!() };
            assert!(contains(&pdf, "Total: USD 480.00"), "{pdf}");

            let made = std::process::Command::new("/usr/bin/textutil")
                .args(["-convert", "docx", "a.txt", "-output", "a.docx"])
                .current_dir(&base)
                .status();
            assert!(made.unwrap().success());
            let Content::Text(word) = read(&base.join("a.docx"), 1).unwrap() else { panic!() };
            assert!(contains(&word, "total: usd 120.00"));

            // Banks often export a web page and call it a Word file.
            fs::write(base.join("export.doc"), "<html><p>Total: USD 9.50</p></html>").unwrap();
            let Content::Text(export) = read(&base.join("export.doc"), 1).unwrap() else {
                panic!()
            };
            assert!(contains(&export, "Total: USD 9.50"), "{export}");

            let icon = "/System/Library/CoreServices/CoreTypes.bundle/Contents/Resources/GenericFolderIcon.icns";
            assert!(matches!(read(Path::new(icon), 1).unwrap(), Content::Jpeg(_)));
        }
        fs::remove_dir_all(base).unwrap();
    }

    #[test]
    fn quotes_must_really_be_there() {
        assert!(contains("Amount\n  due: $480", "amount due: $480"));
        assert!(!contains("Amount due: $480", "Amount due: $4800"));
        assert!(!contains("anything", "  "));
    }
}
