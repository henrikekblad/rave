//! `rav-email-server ocr-worker`: reads one image or PDF from stdin and
//! writes the text Tesseract finds to stdout, page by page. Rave runs it as
//! a child process with resource limits (`super::Ocr::extract`), so a
//! hostile file that crashes a decoder or Tesseract, or eats memory, takes
//! down only the worker.
//!
//! Arguments: `--kind image|pdf --tessdata DIR --langs swe+eng
//! --max-pages N --budget-secs N`. Exit status: 0 with the text (possibly
//! none), `EXIT_UNREADABLE` when the file cannot be read (not an image,
//! damaged, encrypted), `EXIT_CONFIG` when Tesseract cannot start (language
//! data missing). Diagnostics go to stderr, never document text.
//!
//! `--kind pdf-text|doc-text|ppt-text --limit BYTES --budget-ms N`: the text
//! layer of the PDF on stdin, or the text of the Word or PowerPoint file
//! (craft-libs, for those Rave's own readers give up on;
//! `crate::search::builtin::worker_text`), at most `BYTES` of it, on stdout.
//! Exit status: 0 with the text (what was read when the budget ran out with
//! text in hand included), `EXIT_UNREADABLE` (encrypted, damaged, not that
//! kind of file), `EXIT_TIMEOUT` (out of time with no text). Over the memory
//! limit (`RLIMIT_AS`) an allocation fails and the worker aborts (SIGABRT);
//! over the CPU limit the kernel ends it (SIGXCPU, SIGKILL).
//!
//! `--kind jpeg|pdf-jpeg`: see `run_jpeg`.
//!
//! `--kind qr --input image|pdf`: the texts of the QR codes in the picture
//! or PDF on stdin (`super::qr`), a JSON array of strings on stdout (none
//! found: `[]`). Exit status `EXIT_UNREADABLE` when it cannot be read.
//!
//! `--kind barcodes --input image|pdf`: the two-dimensional codes (PDF417,
//! Aztec, QR, Data Matrix) in the picture or PDF on stdin (`super::barcode`),
//! a JSON array of `{"format", "data"}` (data in base64) on stdout. Exit
//! status `EXIT_UNREADABLE` when it cannot be read.
//!
//! `--kind searchable --input image|pdf` (and the OCR arguments): the image,
//! or the PDF of scanned pages, on stdin as a searchable PDF on stdout
//! (`make_searchable`, `super::searchable`). Exit status `EXIT_SKIP` with
//! the reason on stderr when there is nothing to make (a PDF with a text
//! layer, a signed or encrypted one, more pages than `--max-pages`, no text
//! found), `EXIT_TIMEOUT` when the pages took longer than the budget (no
//! partial PDF), else as `--kind image|pdf`. With `--probe` (no Tesseract,
//! nothing written): exit 0 when the PDF is one it would read, `EXIT_SKIP`
//! with the reason when not (`probe_pdf`); a picture always is.

use std::io::{Read, Write};
use std::time::{Duration, Instant};

use super::decode::{self, DecodeError, ImageFormat};
use super::gray::Gray;
use super::pdf;
use super::searchable::{self, Geometry, ImageText, PagePicture, PictureTextPage};

pub const EXIT_UNREADABLE: i32 = 65;
/// No searchable PDF to make (`--kind searchable`).
pub const EXIT_SKIP: i32 = 67;
/// Out of time (`--kind pdf-text|doc-text|ppt-text`), nothing read.
pub const EXIT_TIMEOUT: i32 = 75;
pub const EXIT_CONFIG: i32 = 78;
/// Text a `pdf-text` (or `doc-text`, `ppt-text`) worker writes, at most, whatever is asked.
const MAX_TEXT_LIMIT: usize = 16 << 20;

/// Reads the text of a page (Tesseract; a fake in tests).
pub trait PageReader {
    fn read(&mut self, page: &Gray) -> String;
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Image,
    Pdf,
}

#[derive(Debug, Clone)]
pub struct Options {
    pub kind: Kind,
    /// Pages (TIFF pages, scanned PDF pages) read at most.
    pub max_pages: usize,
    /// No new page is started after this long; what was read is kept.
    pub budget: Duration,
}

/// What `serve` did.
#[derive(Debug, PartialEq, Eq)]
pub enum Served {
    /// Pages read (0: nothing to read, such as a PDF with a text layer).
    Pages(usize),
    Unreadable(String),
    Config(String),
}

/// Decode `data`, read each page with the reader `make` gives (made only
/// when there is a page to read) and write the texts to `out`, a blank
/// line between pages.
pub fn serve<R: PageReader>(data: &[u8], opts: &Options, make: impl FnOnce() -> Result<R, String>, out: &mut dyn Write) -> Served {
    let started = Instant::now();
    let mut reader: Option<R> = None;
    let mut make = Some(make);
    let mut pages = 0usize;
    let mut failed: Option<String> = None;
    // One page: read it, write it. False stops (out of time, no reader).
    let mut page = |g: Gray| -> bool {
        if reader.is_none() {
            match (make.take().expect("made once"))() {
                Ok(r) => reader = Some(r),
                Err(e) => {
                    failed = Some(e);
                    return false;
                }
            }
        }
        let text = reader.as_mut().expect("made").read(&g.limited());
        let text = text.trim();
        if !text.is_empty() {
            let sep: &[u8] = if pages > 0 { b"\n\n" } else { b"" };
            let _ = out.write_all(sep).and_then(|_| out.write_all(text.as_bytes())).and_then(|_| out.flush());
        }
        pages += 1;
        started.elapsed() < opts.budget
    };
    let result = match opts.kind {
        Kind::Image => decode::image_pages(data, opts.max_pages, &mut page).map(|_| ()),
        Kind::Pdf => pdf_pages(data, opts.max_pages, &mut page),
    };
    if let Some(e) = failed {
        return Served::Config(e);
    }
    match result {
        Ok(()) => Served::Pages(pages),
        Err(e) if pages == 0 => Served::Unreadable(e.to_string()),
        Err(_) => Served::Pages(pages),
    }
}

/// The scanned pages of a PDF, each page's images decoded and passed on.
fn pdf_pages(data: &[u8], max_pages: usize, page: &mut dyn FnMut(Gray) -> bool) -> Result<(), DecodeError> {
    let doc = pdf::load(data)?;
    let mut first_error = None;
    let mut any = false;
    'pages: for p in pdf::scanned_pages(&doc, max_pages) {
        for image in &p.images {
            match pdf::decode_image(&doc, image) {
                Ok(g) => {
                    any = true;
                    if !page(g.rotated(p.rotate)) {
                        break 'pages;
                    }
                }
                Err(e) => {
                    eprintln!("page {}: {e}", p.number);
                    first_error.get_or_insert(e);
                }
            }
        }
    }
    match first_error {
        Some(e) if !any => Err(e),
        _ => Ok(()),
    }
}

/// Where the words of a page are (Tesseract's hOCR, parsed; a fake in tests).
pub trait LayoutReader {
    fn layout(&mut self, page: &Gray) -> Layout;
}

/// The lines read from a page, in the pixels of the image given, and the
/// deskew turned before reading (radians, clockwise; 0: none).
#[derive(Debug, Clone, Default)]
pub struct Layout {
    pub lines: Vec<searchable::Line>,
    pub deskew: f64,
}

/// What `make_searchable` made.
#[derive(Debug, PartialEq, Eq)]
pub enum Made {
    Pdf(Vec<u8>),
    /// Nothing to make, and why.
    Skip(String),
    Unreadable(String),
    Config(String),
    /// The pages took longer than the budget.
    Timeout,
}

/// Pictures made into a page are scaled down to this many pixels at most
/// (an A4 page at 400 dpi is 15.5 MP).
const MAX_PICTURE_PIXELS: u64 = 25_000_000;
/// The long side of the JPEG of a HEIC or JPEG 2000 picture.
const PICTURE_SIDE: u32 = 6000;

/// The image or the PDF of scanned pages `data` (`opts.kind`) as a
/// searchable PDF: each page read with the reader `make` gives (made when a
/// page is there to read). All pages or none: over the budget is
/// `Made::Timeout`.
pub fn make_searchable<R: LayoutReader>(data: &[u8], opts: &Options, make: impl FnOnce() -> Result<R, String>) -> Made {
    let started = Instant::now();
    let mut reader: Option<R> = None;
    let mut make = Some(make);
    let mut failed: Option<String> = None;
    let mut out_of_time = false;
    let mut words = 0usize;
    // Read one upright page; `None` stops (out of time, no reader).
    let mut read = |up: &Gray| -> Option<(Layout, f64, f64)> {
        if started.elapsed() >= opts.budget {
            out_of_time = true;
            return None;
        }
        if reader.is_none() {
            match (make.take().expect("made once"))() {
                Ok(r) => reader = Some(r),
                Err(e) => {
                    failed = Some(e);
                    return None;
                }
            }
        }
        let small = up.clone().limited();
        let layout = reader.as_mut().expect("made").layout(&small);
        words += layout.lines.iter().map(|l| l.words.len()).sum::<usize>();
        Some((layout, f64::from(small.width), f64::from(small.height)))
    };
    let made = match opts.kind {
        Kind::Image => searchable_picture(data, opts.max_pages, &mut read),
        Kind::Pdf => searchable_pdf(data, opts.max_pages, &mut read),
    };
    if let Some(e) = failed {
        return Made::Config(e);
    }
    if out_of_time {
        return Made::Timeout;
    }
    match made {
        Ok(Err(skip)) => Made::Skip(skip),
        Ok(Ok(_)) if words == 0 => Made::Skip("no text found".into()),
        Ok(Ok(pdf)) => Made::Pdf(pdf),
        Err(e) => Made::Unreadable(e.to_string()),
    }
}

type ReadPage<'a> = dyn FnMut(&Gray) -> Option<(Layout, f64, f64)> + 'a;

/// The pages of a picture made and read. `Ok(Err(why))`: nothing to make.
fn searchable_picture(data: &[u8], max_pages: usize, read: &mut ReadPage<'_>) -> Result<Result<Vec<u8>, String>, DecodeError> {
    let mut pages = Vec::new();
    let mut stopped = false;
    let n = picture_pages(data, max_pages + 1, &mut |picture, up| {
        if pages.len() >= max_pages {
            return false;
        }
        let Some((layout, ocr_w, ocr_h)) = read(&up) else {
            stopped = true;
            return false;
        };
        let geometry = Geometry {
            quarter_turns: picture.quarter_turns,
            up_w: f64::from(up.width),
            up_h: f64::from(up.height),
            ocr_w,
            ocr_h,
            deskew: layout.deskew,
        };
        let text = (!layout.lines.is_empty()).then_some((layout.lines, geometry));
        pages.push(PictureTextPage { picture, text });
        true
    });
    if stopped {
        return Ok(Err("stopped".into()));
    }
    if n? > max_pages {
        return Ok(Err(format!("more than {max_pages} pages")));
    }
    Ok(searchable::picture_pdf(pages))
}

/// The pages of a picture file, each as the picture to put on the page and
/// its grey image upright (for the OCR), passed to `page` as they come.
fn picture_pages(data: &[u8], max_pages: usize, page: &mut dyn FnMut(PagePicture, Gray) -> bool) -> Result<usize, DecodeError> {
    match decode::sniff(data) {
        Some(ImageFormat::Jpeg) => {
            let (picture, up) = jpeg_picture(data.to_vec())?;
            page(picture, up);
            Ok(1)
        }
        // A JPEG of it (upright: HEIF's own transforms applied).
        Some(ImageFormat::Heif) => {
            let (picture, up) = jpeg_picture(super::heif::to_jpeg(data, PICTURE_SIDE, 90)?)?;
            page(picture, up);
            Ok(1)
        }
        Some(ImageFormat::Jpeg2000) => {
            let (picture, up) = jpeg_picture(super::jpx::to_jpeg(data, PICTURE_SIDE, 90)?)?;
            page(picture, up);
            Ok(1)
        }
        // Every page, grey (scanners' TIFFs are black and white or grey);
        // a page that cannot be read fails the whole file (none is left out).
        Some(ImageFormat::Tiff) => {
            let count = decode::tiff_page_count(data, max_pages)?;
            let mut failed = None;
            let n = decode::image_pages(data, max_pages, &mut |g| match grey_picture(&g) {
                Ok(p) => page(p, g),
                Err(e) => {
                    failed = Some(e);
                    false
                }
            })?;
            match failed {
                Some(e) => Err(e),
                None if n < count && n < max_pages => Err(DecodeError::Invalid("a TIFF page could not be read".into())),
                None => Ok(n.max(count)),
            }
        }
        Some(format @ (ImageFormat::Png | ImageFormat::Webp)) => {
            let format = if format == ImageFormat::Png { image::ImageFormat::Png } else { image::ImageFormat::WebP };
            let (picture, up) = encoded_picture(decode_upright(data, format)?)?;
            page(picture, up);
            Ok(1)
        }
        None => Err(DecodeError::Unsupported("not a PNG, JPEG, WebP, TIFF, JPEG 2000 or HEIC image".into())),
    }
}

/// A JPEG's precision, components, width and height (its SOF segment).
fn jpeg_frame(data: &[u8]) -> Option<(u8, u8, u32, u32)> {
    let mut i = 2;
    while i + 4 <= data.len() {
        if data[i] != 0xFF {
            return None;
        }
        let marker = data[i + 1];
        if marker == 0xFF {
            i += 1;
            continue;
        }
        let len = usize::from(u16::from_be_bytes([data[i + 2], data[i + 3]]));
        // SOF0..SOF15 but DHT (C4), JPG (C8) and DAC (CC).
        if (0xC0..=0xCF).contains(&marker) && !matches!(marker, 0xC4 | 0xC8 | 0xCC) {
            let s = data.get(i + 4..i + 4 + 6)?;
            return Some((s[0], s[5], u32::from(u16::from_be_bytes([s[3], s[4]])), u32::from(u16::from_be_bytes([s[1], s[2]]))));
        }
        if marker == 0xDA || len < 2 {
            return None;
        }
        i += 2 + len;
    }
    None
}

/// A JPEG on the page as it is (8-bit grey or colour, turned by its EXIF
/// orientation when drawn), else decoded and made again.
fn jpeg_picture(data: Vec<u8>) -> Result<(PagePicture, Gray), DecodeError> {
    use image::ImageDecoder;
    use image::metadata::Orientation;
    let turns = image::codecs::jpeg::JpegDecoder::new(std::io::Cursor::new(&data))
        .map_err(decode::invalid)
        .map(|mut d| d.orientation().unwrap_or(Orientation::NoTransforms))
        .map(|o| match o {
            Orientation::NoTransforms => Some(0),
            Orientation::Rotate90 => Some(1),
            Orientation::Rotate180 => Some(2),
            Orientation::Rotate270 => Some(3),
            _ => None,
        })?;
    if let (Some(turns), Some((8, components @ (1 | 3), w, h))) = (turns, jpeg_frame(&data)) {
        let raw = decode::single_image(&data, ImageFormat::Jpeg)?;
        if (raw.width, raw.height) == (w, h) {
            let up = raw.rotated(i64::from(turns) * 90);
            return Ok((PagePicture::jpeg(data, w, h, components, turns), up));
        }
    }
    // CMYK, 12-bit, mirrored: made again.
    encoded_picture(decode_upright(&data, image::ImageFormat::Jpeg)?)
}

/// A picture decoded within the OCR's limits, upright by its EXIF orientation.
fn decode_upright(data: &[u8], format: image::ImageFormat) -> Result<image::DynamicImage, DecodeError> {
    use image::ImageDecoder;
    let mut reader = image::ImageReader::with_format(std::io::Cursor::new(data), format);
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(100_000);
    limits.max_image_height = Some(100_000);
    limits.max_alloc = Some(super::gray::MAX_DECODE_PIXELS * 4 + (16 << 20));
    reader.limits(limits);
    let mut decoder = reader.into_decoder().map_err(decode::invalid)?;
    let (w, h) = decoder.dimensions();
    decode::check_size(u64::from(w), u64::from(h))?;
    let orientation = decoder.orientation().unwrap_or(image::metadata::Orientation::NoTransforms);
    let mut img = image::DynamicImage::from_decoder(decoder).map_err(decode::invalid)?;
    img.apply_orientation(orientation);
    Ok(img)
}

/// A decoded picture on a page: black and white as 1-bit, else a JPEG (grey
/// or colour), on white where it was transparent, scaled down to
/// [`MAX_PICTURE_PIXELS`]; with its grey image for the OCR.
fn encoded_picture(img: image::DynamicImage) -> Result<(PagePicture, Gray), DecodeError> {
    use image::DynamicImage;
    let pixels = u64::from(img.width()) * u64::from(img.height());
    let img = if pixels > MAX_PICTURE_PIXELS {
        let f = (MAX_PICTURE_PIXELS as f64 / pixels as f64).sqrt();
        let (w, h) = (((f64::from(img.width()) * f) as u32).max(1), ((f64::from(img.height()) * f) as u32).max(1));
        img.resize_exact(w, h, image::imageops::FilterType::Triangle)
    } else {
        img
    };
    let grey_only = !img.color().has_color();
    let img = if img.color().has_alpha() {
        let mut rgba = img.into_rgba8();
        for p in rgba.pixels_mut() {
            let a = u32::from(p[3]);
            for c in 0..3 {
                p[c] = ((u32::from(p[c]) * a + 255 * (255 - a)) / 255) as u8;
            }
            p[3] = 255;
        }
        DynamicImage::ImageRgba8(rgba)
    } else {
        img
    };
    let luma = img.to_luma8();
    let (w, h) = luma.dimensions();
    let up = Gray { width: w, height: h, data: luma.into_raw() };
    if grey_only {
        return Ok((grey_picture(&up)?, up));
    }
    let rgb = DynamicImage::ImageRgb8(img.into_rgb8());
    let mut out = Vec::new();
    let enc = image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, searchable::JPEG_QUALITY);
    rgb.write_with_encoder(enc).map_err(|e| DecodeError::Invalid(format!("JPEG: {e}")))?;
    Ok((PagePicture::jpeg(out, w, h, 3, 0), up))
}

/// A grey page: 1-bit when black and white only, else a grey JPEG.
fn grey_picture(g: &Gray) -> Result<PagePicture, DecodeError> {
    if searchable::is_bilevel(g) {
        return Ok(PagePicture::bilevel(g));
    }
    let img = image::GrayImage::from_raw(g.width, g.height, g.data.clone()).ok_or_else(|| DecodeError::Invalid("grey page".into()))?;
    let mut out = Vec::new();
    let enc = image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, searchable::JPEG_QUALITY);
    image::DynamicImage::ImageLuma8(img).write_with_encoder(enc).map_err(|e| DecodeError::Invalid(format!("JPEG: {e}")))?;
    Ok(PagePicture::jpeg(out, g.width, g.height, 1, 0))
}

/// A PDF and its scanned pages, or why it is not one to make searchable.
type Scanned = Result<(lopdf::Document, Vec<pdf::ScannedPage>), String>;

/// The PDF `data` and its scanned pages, when it is one to make
/// searchable. `Ok(Err(why))`: not one (encrypted, signed, a text layer,
/// no scans, too many pages).
fn scanned_pdf(data: &[u8], max_pages: usize) -> Result<Scanned, DecodeError> {
    let doc = match pdf::load(data) {
        Ok(doc) => doc,
        Err(DecodeError::Unsupported(why)) => return Ok(Err(why)),
        Err(e) => return Err(e),
    };
    if pdf::is_signed(&doc) {
        return Ok(Err("signed PDF".into()));
    }
    match pdf::image_only_pages(&doc, max_pages) {
        Ok(pages) => Ok(Ok((doc, pages))),
        Err(why) => Ok(Err(format!("{why:?}"))),
    }
}

/// `--probe`: whether the PDF `data` is one `make_searchable` would read
/// (scanned pages only, not signed or encrypted), without reading it.
/// `Ok(Err(why))`: it is not, as `Made::Skip` would say.
pub fn probe_pdf(data: &[u8], max_pages: usize) -> Result<Result<(), String>, DecodeError> {
    Ok(scanned_pdf(data, max_pages)?.map(|_| ()))
}

/// A PDF of scanned pages with their text added. `Ok(Err(why))`: not one
/// to make searchable.
fn searchable_pdf(data: &[u8], max_pages: usize, read: &mut ReadPage<'_>) -> Result<Result<Vec<u8>, String>, DecodeError> {
    let (doc, pages) = match scanned_pdf(data, max_pages)? {
        Ok(found) => found,
        Err(why) => return Ok(Err(why)),
    };
    let (mut texts, mut decoded, mut first_error) = (Vec::new(), 0usize, None);
    for p in &pages {
        let mut images = Vec::new();
        for (image, placement) in p.images.iter().zip(&p.placements) {
            let Some(turns) = searchable::quarter_turns(placement, p.rotate) else { continue };
            let raw = match pdf::decode_image(&doc, image) {
                Ok(g) => g,
                Err(e) => {
                    eprintln!("page {}: {e}", p.number);
                    first_error.get_or_insert(e);
                    continue;
                }
            };
            decoded += 1;
            let (raw_w, raw_h) = (f64::from(raw.width), f64::from(raw.height));
            let up = raw.rotated(i64::from(turns) * 90);
            let Some((layout, ocr_w, ocr_h)) = read(&up) else { return Ok(Err("stopped".into())) };
            let geometry = Geometry { quarter_turns: turns, up_w: f64::from(up.width), up_h: f64::from(up.height), ocr_w, ocr_h, deskew: layout.deskew };
            images.push(ImageText { placement: *placement, raw_w, raw_h, geometry, lines: layout.lines });
        }
        texts.push((p.id, images));
    }
    match first_error {
        Some(e) if decoded == 0 => Err(e),
        _ => Ok(searchable::add_text_layers(doc, texts)),
    }
}

/// The `ocr-worker` subcommand. Returns the exit status.
pub fn run(args: &[String]) -> i32 {
    let arg = |name: &str| args.iter().position(|a| a == name).and_then(|i| args.get(i + 1)).map(String::as_str);
    if let Some(kind @ ("jpeg" | "pdf-jpeg")) = arg("--kind") {
        let max_side = arg("--max-side").and_then(|v| v.parse().ok()).unwrap_or(super::render::PREVIEW_SIDE);
        let quality = arg("--quality").and_then(|v| v.parse().ok()).unwrap_or(super::render::PREVIEW_QUALITY);
        return run_jpeg(kind == "pdf-jpeg", max_side, quality);
    }
    if let Some(kind @ ("qr" | "barcodes")) = arg("--kind") {
        return run_codes(kind == "barcodes", arg("--input") == Some("pdf"));
    }
    if let Some(kind) = arg("--kind").and_then(crate::search::builtin::WorkerKind::from_arg) {
        let limit = arg("--limit").and_then(|v| v.parse().ok()).unwrap_or(1 << 20);
        let budget = Duration::from_millis(arg("--budget-ms").and_then(|v| v.parse().ok()).unwrap_or(30_000));
        return run_text(kind, limit, budget);
    }
    let searchable = arg("--kind") == Some("searchable");
    let kind = match arg(if searchable { "--input" } else { "--kind" }) {
        Some("pdf") => Kind::Pdf,
        _ => Kind::Image,
    };
    let opts = Options {
        kind,
        max_pages: arg("--max-pages").and_then(|v| v.parse().ok()).unwrap_or(20),
        budget: Duration::from_secs(arg("--budget-secs").and_then(|v| v.parse().ok()).unwrap_or(60)),
    };
    let mut data = Vec::new();
    if let Err(e) = std::io::stdin().lock().read_to_end(&mut data) {
        eprintln!("reading the input: {e}");
        return 1;
    }
    // A quick look, no Tesseract: is this PDF a scan to make searchable?
    // (A picture always is.)
    if searchable && args.iter().any(|a| a == "--probe") {
        if kind == Kind::Image {
            return 0;
        }
        return match probe_pdf(&data, opts.max_pages) {
            Ok(Ok(())) => 0,
            Ok(Err(why)) => {
                eprintln!("{why}");
                EXIT_SKIP
            }
            Err(e) => {
                eprintln!("{e}");
                EXIT_UNREADABLE
            }
        };
    }
    let tessdata = arg("--tessdata").unwrap_or("/usr/share/rave/tessdata").to_string();
    let langs = arg("--langs").unwrap_or("eng").to_string();
    let stdout = std::io::stdout();
    let mut out = stdout.lock();
    if searchable {
        return match make_searchable(&data, &opts, || make_reader(&tessdata, &langs)) {
            Made::Pdf(pdf) => match out.write_all(&pdf).and_then(|_| out.flush()) {
                Ok(()) => 0,
                Err(e) => {
                    eprintln!("writing the PDF: {e}");
                    1
                }
            },
            Made::Skip(why) => {
                eprintln!("{why}");
                EXIT_SKIP
            }
            Made::Unreadable(e) => {
                eprintln!("{e}");
                EXIT_UNREADABLE
            }
            Made::Config(e) => {
                eprintln!("{e}");
                EXIT_CONFIG
            }
            Made::Timeout => {
                eprintln!("out of time");
                EXIT_TIMEOUT
            }
        };
    }
    match serve(&data, &opts, || make_reader(&tessdata, &langs), &mut out) {
        Served::Pages(_) => 0,
        Served::Unreadable(e) => {
            eprintln!("{e}");
            EXIT_UNREADABLE
        }
        Served::Config(e) => {
            eprintln!("{e}");
            EXIT_CONFIG
        }
    }
}

/// `--kind qr`: a picture or PDF on stdin, its QR codes' texts on stdout
/// (JSON); `--kind barcodes` (`all`): all its two-dimensional codes.
fn run_codes(all: bool, pdf: bool) -> i32 {
    let mut data = Vec::new();
    if let Err(e) = std::io::stdin().lock().read_to_end(&mut data) {
        eprintln!("reading the input: {e}");
        return 1;
    }
    let found = if all {
        super::barcode::codes(&data, pdf).map(|c| serde_json::to_vec(&c))
    } else {
        super::qr::codes(&data, pdf).map(|c| serde_json::to_vec(&c))
    };
    match found {
        Ok(json) => {
            let json = json.unwrap_or_else(|_| b"[]".to_vec());
            match std::io::stdout().lock().write_all(&json) {
                Ok(()) => 0,
                Err(e) => {
                    eprintln!("writing the codes: {e}");
                    1
                }
            }
        }
        Err(e) => {
            eprintln!("{e}");
            EXIT_UNREADABLE
        }
    }
}

/// `--kind pdf-text|doc-text|ppt-text`: a file on stdin, its text on stdout.
fn run_text(kind: crate::search::builtin::WorkerKind, limit: usize, budget: Duration) -> i32 {
    use crate::search::builtin::{self, Fail};
    // The reader stops at the deadline by unwinding: not worth a message.
    let hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        if !builtin::is_deadline_panic(info.payload()) {
            hook(info);
        }
    }));
    let mut data = Vec::new();
    if let Err(e) = std::io::stdin().lock().read_to_end(&mut data) {
        eprintln!("reading the input: {e}");
        return 1;
    }
    let deadline = Instant::now() + budget;
    match builtin::worker_text(kind, &data, limit.min(MAX_TEXT_LIMIT), deadline) {
        Ok(text) => match std::io::stdout().lock().write_all(text.as_bytes()) {
            Ok(()) => 0,
            Err(e) => {
                eprintln!("writing the text: {e}");
                1
            }
        },
        Err(Fail::Timeout) => {
            eprintln!("out of time");
            EXIT_TIMEOUT
        }
        Err(Fail::Unreadable(e)) => {
            eprintln!("{e}");
            EXIT_UNREADABLE
        }
    }
}

/// `--kind jpeg`: a HEIC/HEIF picture, a PSD/PSB file (its composite) or a
/// JPEG 2000 file on stdin, a JPEG of it on stdout;
/// `--kind pdf-jpeg`: a PDF on stdin, its first page as a JPEG on stdout
/// (`super::render`).
fn run_jpeg(pdf: bool, max_side: u32, quality: u8) -> i32 {
    let mut data = Vec::new();
    if let Err(e) = std::io::stdin().lock().read_to_end(&mut data) {
        eprintln!("reading the input: {e}");
        return 1;
    }
    let made = if pdf {
        super::pdf_thumb::first_page_jpeg(&data, max_side, quality)
    } else if super::psd::is_psd(&data) {
        super::psd::to_jpeg(&data, max_side, quality)
    } else if super::jpx::is_jpx(&data) {
        super::jpx::to_jpeg(&data, max_side, quality)
    } else {
        super::heif::to_jpeg(&data, max_side, quality)
    };
    match made {
        Ok(jpeg) => match std::io::stdout().lock().write_all(&jpeg) {
            Ok(()) => 0,
            Err(e) => {
                eprintln!("writing the JPEG: {e}");
                1
            }
        },
        Err(e) => {
            // Not a picture (or PDF) the worker reads, damaged or too large.
            eprintln!("{e}");
            EXIT_UNREADABLE
        }
    }
}

#[cfg(feature = "ocr")]
fn make_reader(tessdata: &str, langs: &str) -> Result<impl PageReader + LayoutReader, String> {
    struct Tess(super::tess::Engine);
    impl PageReader for Tess {
        fn read(&mut self, page: &Gray) -> String {
            self.0.read(page)
        }
    }
    impl LayoutReader for Tess {
        fn layout(&mut self, page: &Gray) -> Layout {
            let (hocr, deskew) = self.0.layout(page);
            Layout { lines: searchable::parse_hocr(&hocr), deskew }
        }
    }
    super::tess::Engine::new(tessdata, langs).map(Tess).map_err(|e| e.0)
}

#[cfg(not(feature = "ocr"))]
fn make_reader(_tessdata: &str, _langs: &str) -> Result<NoOcr, String> {
    Err("this build of Rave has no OCR (cargo feature `ocr`)".into())
}

#[cfg(not(feature = "ocr"))]
pub struct NoOcr;

#[cfg(not(feature = "ocr"))]
impl PageReader for NoOcr {
    fn read(&mut self, _page: &Gray) -> String {
        String::new()
    }
}

#[cfg(not(feature = "ocr"))]
impl LayoutReader for NoOcr {
    fn layout(&mut self, _page: &Gray) -> Layout {
        Layout::default()
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use crate::ocr::decode::tests::{bars, g4_tiff};
    use crate::ocr::pdf::tests::{jbig2_mmr, pdf_with_images};
    use lopdf::{Stream, dictionary};

    /// Reports each page's size and how much of it is dark.
    pub struct Fake;
    impl PageReader for Fake {
        fn read(&mut self, page: &Gray) -> String {
            format!("page {}x{} dark {:.2}", page.width, page.height, page.dark_share())
        }
    }

    fn opts(kind: Kind) -> Options {
        Options { kind, max_pages: 10, budget: Duration::from_secs(60) }
    }

    fn run_fake(data: &[u8], o: &Options) -> (Served, String) {
        let mut out = Vec::new();
        let served = serve(data, o, || Ok(Fake), &mut out);
        (served, String::from_utf8(out).unwrap())
    }

    #[test]
    fn tiff_pages_are_read_in_order() {
        let (served, text) = run_fake(&g4_tiff(&bars(320, 200), 3), &opts(Kind::Image));
        assert_eq!(served, Served::Pages(3));
        assert_eq!(text, ["page 320x200 dark 0.19"; 3].join("\n\n"));
        let (served, _) = run_fake(&g4_tiff(&bars(320, 200), 3), &Options { max_pages: 2, ..opts(Kind::Image) });
        assert_eq!(served, Served::Pages(2));
    }

    #[test]
    fn scanned_pdf_pages_with_ccitt_and_jbig2() {
        let page = bars(640, 400);
        let ccitt = Stream::new(
            dictionary! { "Type" => "XObject", "Subtype" => "Image", "Width" => 640, "Height" => 400, "ImageMask" => true,
                "Filter" => "CCITTFaxDecode", "DecodeParms" => dictionary! { "K" => -1, "Columns" => 640 } },
            crate::ocr::decode::tests::g4(&page),
        );
        let jbig2 = Stream::new(
            dictionary! { "Type" => "XObject", "Subtype" => "Image", "Width" => 640, "Height" => 400, "ColorSpace" => "DeviceGray",
                "BitsPerComponent" => 1, "Filter" => "JBIG2Decode" },
            jbig2_mmr(&page),
        );
        let (served, text) = run_fake(&pdf_with_images(vec![ccitt, jbig2], None), &opts(Kind::Pdf));
        assert_eq!(served, Served::Pages(2));
        assert_eq!(text, "page 640x400 dark 0.19\n\npage 640x400 dark 0.19");
    }

    #[test]
    fn scanned_pdf_pages_with_jpeg_2000() {
        let (served, text) = run_fake(&crate::ocr::jpx::tests::fixture("letter.pdf"), &opts(Kind::Pdf));
        assert_eq!(served, Served::Pages(1));
        assert!(text.starts_with("page 1700x700 dark"), "{text}");
    }

    #[test]
    fn jpeg_2000_files_are_read() {
        let jp2 = crate::ocr::jpx::tests::fixture("letter.jp2");
        let (served, text) = run_fake(&jp2, &opts(Kind::Image));
        assert_eq!(served, Served::Pages(1));
        assert!(text.starts_with("page 1700x700 dark"), "{text}");
        // Black half and red quarter count as dark.
        let (served, text) = run_fake(&crate::ocr::jpx::tests::fixture("halves.j2k"), &opts(Kind::Image));
        assert_eq!((served, text.as_str()), (Served::Pages(1), "page 64x32 dark 0.75"));
        assert!(matches!(run_fake(&jp2[..200], &opts(Kind::Image)).0, Served::Unreadable(_)));
    }

    #[test]
    fn a_pdf_with_a_text_layer_needs_no_tesseract() {
        let img = Stream::new(
            dictionary! { "Type" => "XObject", "Subtype" => "Image", "Width" => 640, "Height" => 400, "ColorSpace" => "DeviceGray", "BitsPerComponent" => 8 },
            bars(640, 400).data,
        );
        let pdf = pdf_with_images(vec![img], Some("Offert: this PDF has its own text layer, Rave reads it."));
        let mut out = Vec::new();
        let served = serve(&pdf, &opts(Kind::Pdf), || -> Result<Fake, String> { panic!("no page to read") }, &mut out);
        assert_eq!(served, Served::Pages(0));
        assert!(out.is_empty());
    }

    #[test]
    fn heic_photos_are_read() {
        let heic = crate::ocr::heif::tests::fixture("letter.heic");
        let (served, text) = run_fake(&heic, &opts(Kind::Image));
        if cfg!(feature = "heic") {
            assert_eq!(served, Served::Pages(1));
            assert!(text.starts_with("page 1700x700 dark"), "{text}");
        } else {
            assert!(matches!(served, Served::Unreadable(e) if e.contains("feature `heic`")));
        }
        // Damaged: unreadable, the worker carries on to say so.
        assert!(matches!(run_fake(&heic[..heic.len() / 2], &opts(Kind::Image)).0, Served::Unreadable(_)));
    }

    #[test]
    fn unreadable_input_and_missing_language_data() {
        assert!(matches!(run_fake(b"not an image", &opts(Kind::Image)).0, Served::Unreadable(_)));
        assert!(matches!(run_fake(b"%PDF-1.7 broken", &opts(Kind::Pdf)).0, Served::Unreadable(_)));
        let mut out = Vec::new();
        let served = serve(&g4_tiff(&bars(64, 64), 1), &opts(Kind::Image), || -> Result<Fake, String> { Err("no swe.traineddata".into()) }, &mut out);
        assert_eq!(served, Served::Config("no swe.traineddata".into()));
    }

    #[test]
    fn the_budget_stops_after_the_current_page() {
        let o = Options { budget: Duration::ZERO, ..opts(Kind::Image) };
        assert_eq!(run_fake(&g4_tiff(&bars(64, 64), 3), &o).0, Served::Pages(1));
    }

    /// Lays out one line on each page: "Kvitto" and the page's size as read.
    pub struct FakeLayout;
    impl LayoutReader for FakeLayout {
        fn layout(&mut self, page: &Gray) -> Layout {
            let (w, h) = (f64::from(page.width), f64::from(page.height));
            let word = |text: String, x0: f64, x1: f64| searchable::Word { text, x0: w * x0, x1: w * x1, baseline: h * 0.2 };
            Layout {
                lines: vec![searchable::Line {
                    size: h / 10.0,
                    words: vec![word("Kvitto".into(), 0.1, 0.4), word(format!("{}x{}", page.width, page.height), 0.5, 0.9)],
                }],
                deskew: 0.0,
            }
        }
    }

    /// Finds nothing on any page.
    struct Blank;
    impl LayoutReader for Blank {
        fn layout(&mut self, _page: &Gray) -> Layout {
            Layout::default()
        }
    }

    pub fn make_fake(data: &[u8], kind: Kind) -> Made {
        make_searchable(data, &opts(kind), || Ok(FakeLayout))
    }

    fn made_pdf(m: Made) -> Vec<u8> {
        match m {
            Made::Pdf(p) => p,
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn a_photo_becomes_a_searchable_pdf_with_its_jpeg_as_it_was() {
        // Stored 64×48, shown turned right (EXIF 6): read upright, 48×64.
        let jpeg = crate::files::image_edit::tests::jpeg_with_orientation(64, 48, 6);
        let pdf = made_pdf(make_fake(&jpeg, Kind::Image));
        assert!(pdf.windows(jpeg.len()).any(|w| w == jpeg.as_slice()), "the JPEG's own bytes");
        let text = searchable::tests::pdf_text(&pdf);
        assert!(text.contains("Kvitto") && text.contains("48x64"), "{text}");
        let doc = lopdf::Document::load_mem(&pdf).unwrap();
        let page = doc.get_dictionary(doc.get_pages()[&1]).unwrap();
        let mb: Vec<f32> = page.get(b"MediaBox").unwrap().as_array().unwrap().iter().map(|o| o.as_float().unwrap()).collect();
        assert!(mb[3] > mb[2], "a portrait page: {mb:?}");
        // Made once: the PDF it made has text, nothing more to make.
        assert_eq!(make_fake(&pdf, Kind::Pdf), Made::Skip("HasText".into()));
    }

    #[test]
    fn other_pictures_and_fax_pages() {
        // A PNG: made into a JPEG (grey: no colour in it).
        let png = {
            let g = bars(320, 200);
            let mut out = Vec::new();
            image::DynamicImage::ImageLuma8(image::GrayImage::from_raw(320, 200, g.data.iter().map(|p| p / 2 + 60).collect()).unwrap())
                .write_to(&mut std::io::Cursor::new(&mut out), image::ImageFormat::Png)
                .unwrap();
            out
        };
        let pdf = made_pdf(make_fake(&png, Kind::Image));
        assert!(searchable::tests::pdf_text(&pdf).contains("320x200"));
        assert!(pdf.windows(10).any(|w| w == b"/DCTDecode"));
        // A three-page G4 TIFF: three pages, black and white kept 1-bit.
        let tiff = g4_tiff(&bars(320, 200), 3);
        let pdf = made_pdf(make_fake(&tiff, Kind::Image));
        let doc = lopdf::Document::load_mem(&pdf).unwrap();
        assert_eq!(doc.get_pages().len(), 3);
        assert!(!pdf.windows(10).any(|w| w == b"/DCTDecode"));
        // More pages than are read: not made (no PDF with pages missing).
        let o = Options { max_pages: 2, ..opts(Kind::Image) };
        assert!(matches!(make_searchable(&tiff, &o, || Ok(FakeLayout)), Made::Skip(why) if why.contains("more than 2")));
        assert!(matches!(make_fake(b"GIF89a", Kind::Image), Made::Unreadable(_)));
    }

    #[test]
    fn scanned_pdfs_only() {
        let img = || {
            Stream::new(
                dictionary! { "Type" => "XObject", "Subtype" => "Image", "Width" => 640, "Height" => 400, "ColorSpace" => "DeviceGray", "BitsPerComponent" => 8 },
                bars(640, 400).data,
            )
        };
        let scan = pdf_with_images(vec![img(), img()], None);
        let pdf = made_pdf(make_fake(&scan, Kind::Pdf));
        let text = searchable::tests::pdf_text(&pdf);
        assert_eq!(text.matches("640x400").count(), 2, "{text}");
        // A PDF with text of its own is left alone.
        let typed = pdf_with_images(vec![img()], Some("Offert: this PDF has its own text layer, Rave reads it."));
        assert_eq!(make_fake(&typed, Kind::Pdf), Made::Skip("HasText".into()));
        // The probe says the same without reading a page.
        assert_eq!(probe_pdf(&scan, 20).unwrap(), Ok(()));
        assert_eq!(probe_pdf(&typed, 20).unwrap(), Err("HasText".into()));
        assert_eq!(probe_pdf(&scan, 1).unwrap(), Err("TooManyPages".into()));
        assert!(probe_pdf(b"%PDF-1.4 not really", 20).is_err());
        // Signed: never changed.
        let mut doc = lopdf::Document::load_mem(&scan).unwrap();
        let form = doc.add_object(dictionary! { "SigFlags" => 3, "Fields" => Vec::<lopdf::Object>::new() });
        doc.catalog_mut().unwrap().set("AcroForm", form);
        let mut signed = Vec::new();
        doc.save_to(&mut signed).unwrap();
        assert_eq!(make_fake(&signed, Kind::Pdf), Made::Skip("signed PDF".into()));
        assert_eq!(probe_pdf(&signed, 20).unwrap(), Err("signed PDF".into()));
        // Too many pages, no text found, out of time, no Tesseract.
        let o = Options { max_pages: 1, ..opts(Kind::Pdf) };
        assert_eq!(make_searchable(&scan, &o, || Ok(FakeLayout)), Made::Skip("TooManyPages".into()));
        assert_eq!(make_searchable(&scan, &opts(Kind::Pdf), || Ok(Blank)), Made::Skip("no text found".into()));
        let o = Options { budget: Duration::ZERO, ..opts(Kind::Pdf) };
        assert_eq!(make_searchable(&scan, &o, || Ok(FakeLayout)), Made::Timeout);
        assert_eq!(make_searchable(&scan, &opts(Kind::Pdf), || -> Result<FakeLayout, String> { Err("no swe".into()) }), Made::Config("no swe".into()));
    }

    #[test]
    fn jpeg_frames_are_read() {
        let jpeg = crate::files::image_edit::tests::jpeg_with_orientation(64, 48, 1);
        assert_eq!(jpeg_frame(&jpeg), Some((8, 3, 64, 48)));
        assert_eq!(jpeg_frame(b"\xFF\xD8\xFF"), None);
    }
}

/// Real Tesseract on generated pages with Swedish text (testdata/ocr), in
/// each of the forms a scan arrives in. Needs the `ocr` feature and swe+eng
/// language data (`OCR_TESSDATA`, or the image's /usr/share/rave/tessdata);
/// without the data it says so and passes, unless `OCR_TESSDATA` is set.
#[cfg(all(test, feature = "ocr"))]
mod tesseract_tests {
    use super::*;
    use crate::ocr::decode::tests::{g4, g4_tiff};
    use crate::ocr::pdf::tests::{jbig2_mmr, pdf_with_images};
    use lopdf::{Stream, dictionary};

    fn tessdata() -> Option<String> {
        let dir = std::env::var("OCR_TESSDATA").unwrap_or_else(|_| crate::ocr::IMAGE_TESSDATA.to_string());
        let ok = ["swe", "eng"].iter().all(|l| std::path::Path::new(&dir).join(format!("{l}.traineddata")).is_file());
        // CI sets OCR_TESSDATA: there the data must be found.
        assert!(ok || std::env::var_os("OCR_TESSDATA").is_none(), "no swe+eng language data in OCR_TESSDATA={dir}");
        if !ok {
            eprintln!("skipped: no swe+eng language data in {dir} (set OCR_TESSDATA)");
        }
        ok.then_some(dir)
    }

    fn fixture(name: &str) -> Vec<u8> {
        std::fs::read(format!("{}/testdata/ocr/{name}", concat!(env!("CARGO_MANIFEST_DIR"), "/../.."))).unwrap()
    }

    /// Share of the expected words (with repeats) found in `got`.
    fn recall(expected: &str, got: &str) -> f64 {
        let words = |t: &str| t.split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).map(str::to_lowercase).collect::<Vec<_>>();
        let mut have = std::collections::HashMap::<String, usize>::new();
        for w in words(got) {
            *have.entry(w).or_default() += 1;
        }
        let want = words(expected);
        let hit = want.iter().filter(|w| have.get_mut(*w).is_some_and(|n| if *n > 0 { *n -= 1; true } else { false })).count();
        hit as f64 / want.len() as f64
    }

    fn read(tessdata: &str, data: &[u8], kind: Kind) -> String {
        let mut out = Vec::new();
        let opts = Options { kind, max_pages: 5, budget: Duration::from_secs(60) };
        let served = serve(data, &opts, || make_reader(tessdata, "swe+eng"), &mut out);
        assert!(matches!(served, Served::Pages(n) if n > 0), "{served:?}");
        String::from_utf8(out).unwrap()
    }

    #[test]
    fn swedish_pages_in_every_form() {
        let Some(tessdata) = tessdata() else { return };
        let letter = String::from_utf8(fixture("letter.txt")).unwrap();
        let receipt = String::from_utf8(fixture("receipt.txt")).unwrap();
        // A clean PNG, and a rotated, noisy JPEG (a phone photo of a receipt).
        for (file, text) in [("letter.png", &letter), ("receipt.jpg", &receipt)] {
            let got = read(&tessdata, &fixture(file), Kind::Image);
            assert!(recall(text, &got) >= 0.95, "{file}: {got}");
            for word in ["årsmöte", "smörgås", "Äpplen", "Ölglas", "välkommen"] {
                if text.contains(word) {
                    assert!(got.to_lowercase().contains(&word.to_lowercase()), "{file}: {word} missing in {got}");
                }
            }
        }
        // The letter as an iPhone photo (HEIC, in tiles).
        #[cfg(feature = "heic")]
        {
            let got = read(&tessdata, &crate::ocr::heif::tests::fixture("letter.heic"), Kind::Image);
            assert!(recall(&letter, &got) >= 0.95, "HEIC: {got}");
        }
        // The letter as an office scanner sends it: black and white, as a
        // G4 TIFF, a CCITT G4 PDF and a JBIG2 PDF.
        let mut page = crate::ocr::decode::single_image(&fixture("letter.png"), crate::ocr::decode::ImageFormat::Png).unwrap();
        for p in &mut page.data {
            *p = if *p < 160 { 0 } else { 255 };
        }
        let image = |filter: &str, data: Vec<u8>, extra: lopdf::Dictionary| {
            let mut d = dictionary! { "Type" => "XObject", "Subtype" => "Image", "Width" => page.width as i64, "Height" => page.height as i64,
                "ColorSpace" => "DeviceGray", "BitsPerComponent" => 1, "Filter" => filter };
            for (k, v) in extra.into_iter() {
                d.set(k, v);
            }
            Stream::new(d, data)
        };
        let ccitt = image("CCITTFaxDecode", g4(&page), dictionary! { "DecodeParms" => dictionary! { "K" => -1, "Columns" => page.width as i64 } });
        let jbig2 = image("JBIG2Decode", jbig2_mmr(&page), dictionary! {});
        for (form, data, kind) in [
            ("G4 TIFF", g4_tiff(&page, 2), Kind::Image),
            ("CCITT PDF", pdf_with_images(vec![ccitt], None), Kind::Pdf),
            ("JBIG2 PDF", pdf_with_images(vec![jbig2], None), Kind::Pdf),
            // Grey JPEG 2000, lossy (1:50), as img2pdf puts a JP2 file in a PDF.
            ("JPEG 2000 PDF", crate::ocr::jpx::tests::fixture("letter.pdf"), Kind::Pdf),
            ("JP2", crate::ocr::jpx::tests::fixture("letter.jp2"), Kind::Image),
        ] {
            let got = read(&tessdata, &data, kind);
            assert!(recall(&letter, &got) >= 0.95, "{form}: {got}");
        }
    }

    #[test]
    fn searchable_pdfs_with_their_text_where_it_is() {
        let Some(tessdata) = tessdata() else { return };
        let letter = String::from_utf8(fixture("letter.txt")).unwrap();
        let receipt = String::from_utf8(fixture("receipt.txt")).unwrap();
        let make = |data: &[u8], kind: Kind| {
            let opts = Options { kind, max_pages: 5, budget: Duration::from_secs(120) };
            match make_searchable(data, &opts, || make_reader(&tessdata, "swe+eng")) {
                Made::Pdf(p) => p,
                other => panic!("{other:?}"),
            }
        };
        // A clean PNG and a phone photo of a receipt (the JPEG kept as it is).
        for (file, text) in [("letter.png", &letter), ("receipt.jpg", &receipt)] {
            let data = fixture(file);
            let pdf = make(&data, Kind::Image);
            let got = searchable::tests::pdf_text(&pdf);
            assert!(recall(text, &got) >= 0.9, "{file}: {got}");
            if file.ends_with(".jpg") {
                assert!(pdf.windows(data.len()).any(|w| w == data.as_slice()), "the JPEG as it was");
                assert!(pdf.len() < data.len() + 200_000, "{} bytes for a {} byte JPEG", pdf.len(), data.len());
            }
        }
        // A black and white scan as an office scanner's PDF (CCITT G4).
        let mut page = crate::ocr::decode::single_image(&fixture("letter.png"), crate::ocr::decode::ImageFormat::Png).unwrap();
        for p in &mut page.data {
            *p = if *p < 160 { 0 } else { 255 };
        }
        let ccitt = Stream::new(
            dictionary! { "Type" => "XObject", "Subtype" => "Image", "Width" => page.width as i64, "Height" => page.height as i64,
                "ColorSpace" => "DeviceGray", "BitsPerComponent" => 1, "Filter" => "CCITTFaxDecode",
                "DecodeParms" => dictionary! { "K" => -1, "Columns" => page.width as i64 } },
            g4(&page),
        );
        let scan = pdf_with_images(vec![ccitt], None);
        let pdf = make(&scan, Kind::Pdf);
        let got = searchable::tests::pdf_text(&pdf);
        assert!(recall(&letter, &got) >= 0.9, "CCITT PDF: {got}");
        assert!(pdf.len() < scan.len() + 200_000);
    }

    #[test]
    fn the_text_layer_turns_back_the_way_the_deskew_turned() {
        // A dark square off the centre, turned as the deskew turns a page.
        let mut g = Gray::white(400, 300);
        for y in 100..106 {
            for x in 300..306 {
                g.data[y * 400 + x] = 0;
            }
        }
        let angle = 0.2f32;
        let turned = crate::ocr::tess::rotate_like_deskew(&g, angle);
        let (mut sx, mut sy, mut n) = (0.0, 0.0, 0.0);
        for y in 0..turned.height {
            for x in 0..turned.width {
                if turned.data[(y * turned.width + x) as usize] < 128 {
                    (sx, sy, n) = (sx + f64::from(x) + 0.5, sy + f64::from(y) + 0.5, n + 1.0);
                }
            }
        }
        assert!(n > 0.0);
        let geometry = Geometry { quarter_turns: 0, up_w: 400.0, up_h: 300.0, ocr_w: 400.0, ocr_h: 300.0, deskew: f64::from(angle) };
        // The page: the image's pixels, y up.
        let m = searchable::text_matrix(&[400.0, 0.0, 0.0, 300.0, 0.0, 0.0], 400.0, 300.0, &geometry);
        let (s, t) = (sx / n, 300.0 - sy / n);
        let (x, y) = (m[0] * s + m[2] * t + m[4], m[1] * s + m[3] * t + m[5]);
        // Back where the square was (303, 103 from the top).
        assert!((x - 303.0).abs() < 2.0 && ((300.0 - y) - 103.0).abs() < 2.0, "({x}, {}) for ({}, {})", 300.0 - y, sx / n, sy / n);
    }
}
