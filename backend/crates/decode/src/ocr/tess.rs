//! Tesseract (LSTM, tessdata_fast) with a light Leptonica clean-up: the
//! page is deskewed, its background evened out, then read with automatic
//! layout (PSM 3), and with a single block (PSM 6) as well when that gave
//! little text for the ink on the page (`merge`).

use std::ffi::CString;

use tesseract_plumbing::leptonica_sys as lept;
use tesseract_plumbing::tesseract_sys as tess;
use tesseract_plumbing::TessBaseApi;

use super::gray::Gray;
use super::merge;

/// An owned Leptonica image, destroyed on drop.
struct Pix(*mut lept::Pix);

impl Drop for Pix {
    fn drop(&mut self) {
        if !self.0.is_null() {
            // SAFETY: the pointer came from Leptonica and is owned here.
            unsafe { lept::pixDestroy(&mut self.0) };
        }
    }
}

impl Pix {
    fn from_gray(g: &Gray) -> Option<Self> {
        // SAFETY: pixCreate returns a zeroed 8 bpp image or null; its rows are
        // `wpl` 32-bit words, filled below within those bounds.
        unsafe {
            let pix = Pix(lept::pixCreate(g.width as i32, g.height as i32, 8));
            if pix.0.is_null() {
                return None;
            }
            let wpl = lept::pixGetWpl(pix.0) as usize;
            let data = lept::pixGetData(pix.0) as *mut u8;
            let w = g.width as usize;
            for y in 0..g.height as usize {
                std::ptr::copy_nonoverlapping(g.data[y * w..].as_ptr(), data.add(y * wpl * 4), w);
            }
            // Leptonica keeps pixels in big-endian words: turn the bytes copied
            // in reading order into that (nothing on a big-endian machine).
            lept::pixEndianByteSwap(pix.0);
            lept::pixSetResolution(pix.0, 300, 300);
            Some(pix)
        }
    }

    /// A Leptonica call that returns a new image, or this one when it fails.
    fn then(self, f: impl FnOnce(*mut lept::Pix) -> *mut lept::Pix) -> Self {
        let next = f(self.0);
        if next.is_null() { self } else { Pix(next) }
    }
}

pub struct Engine {
    api: TessBaseApi,
}

/// Tesseract could not start (missing or broken language data).
#[derive(Debug)]
pub struct InitError(pub String);

impl Engine {
    pub fn new(tessdata: &str, langs: &str) -> Result<Self, InitError> {
        // SAFETY: plain setter; Leptonica's warnings would go to our stderr.
        unsafe { lept::setMsgSeverity(lept::L_SEVERITY_NONE as i32) };
        let mut api = TessBaseApi::create();
        let (path, lang) = (CString::new(tessdata).map_err(|e| InitError(e.to_string()))?, CString::new(langs).map_err(|e| InitError(e.to_string()))?);
        api.init_4(Some(&path), Some(&lang), tess::TessOcrEngineMode_OEM_LSTM_ONLY)
            .map_err(|_| InitError(format!("Tesseract could not load {langs} from {tessdata}")))?;
        let _ = api.set_variable(c"debug_file", c"/dev/null");
        Ok(Self { api })
    }

    /// The text of one page.
    pub fn read(&mut self, page: &Gray) -> String {
        let Some(pix) = Pix::from_gray(page) else { return String::new() };
        // SAFETY: Leptonica returns a new image or null (`then` keeps the old one).
        let pix = pix.then(|p| unsafe { lept::pixDeskew(p, 0) });
        let pix = pix.then(|p| unsafe { lept::pixBackgroundNormSimple(p, std::ptr::null_mut(), std::ptr::null_mut()) });
        let psm3 = self.recognize(&pix, tess::TessPageSegMode_PSM_AUTO);
        if !merge::needs_second_pass(&psm3, glyph_shapes(&pix)) {
            return psm3;
        }
        let psm6 = self.recognize(&pix, tess::TessPageSegMode_PSM_SINGLE_BLOCK);
        merge::merge(&psm3, &psm6)
    }

    /// Where the words of one page are, as hOCR (for a searchable PDF,
    /// `super::searchable`), and the deskew applied before reading
    /// (radians, clockwise; 0 when none was): the clean-up of [`Self::read`]
    /// (deskew, even background), then automatic layout, or a single block
    /// when that finds more words on a page it read little of.
    pub fn layout(&mut self, page: &Gray) -> (String, f64) {
        let Some(pix) = Pix::from_gray(page) else { return (String::new(), 0.0) };
        let (mut angle, mut conf) = (0f32, 0f32);
        let before = pix.0;
        // SAFETY: Leptonica returns a new image, a clone of this one (not
        // deskewed), or null (`then` keeps the old one); the angle and
        // confidence are written to the two floats.
        let pix = pix.then(|p| unsafe { lept::pixDeskewGeneral(p, 0, 0.0, 0.0, 0, 0, &mut angle, &mut conf) });
        // A clone is the same image (Leptonica counts references).
        let deskew = if pix.0 != before { f64::from(angle).to_radians() } else { 0.0 };
        let pix = pix.then(|p| unsafe { lept::pixBackgroundNormSimple(p, std::ptr::null_mut(), std::ptr::null_mut()) });
        let (text3, hocr3) = self.recognize_hocr(&pix, tess::TessPageSegMode_PSM_AUTO);
        if !merge::needs_second_pass(&text3, glyph_shapes(&pix)) {
            return (hocr3, deskew);
        }
        let (text6, hocr6) = self.recognize_hocr(&pix, tess::TessPageSegMode_PSM_SINGLE_BLOCK);
        let words = |t: &str| t.split_whitespace().count();
        (if words(&text6) > words(&text3) { hocr6 } else { hocr3 }, deskew)
    }

    /// The text and the hOCR of one reading.
    fn recognize_hocr(&mut self, pix: &Pix, mode: tess::TessPageSegMode) -> (String, String) {
        let text = self.recognize(pix, mode);
        let hocr = self.api.get_hocr_text(0).map(|t| t.as_ref().to_string_lossy().into_owned()).unwrap_or_default();
        (text, hocr)
    }

    fn recognize(&mut self, pix: &Pix, mode: tess::TessPageSegMode) -> String {
        self.api.set_page_seg_mode(mode);
        // SAFETY: the plumbing Pix only borrows the pointer (it has no Drop);
        // Tesseract takes its own reference to the image (pixClone).
        let borrowed = unsafe { tesseract_plumbing::leptonica_plumbing::Pix::new_from_pointer(pix.0) };
        self.api.set_image_2(&borrowed);
        self.api.set_source_resolution(300);
        if self.api.recognize().is_err() {
            return String::new();
        }
        self.api.get_utf8_text().map(|t| t.as_ref().to_string_lossy().into_owned()).unwrap_or_default()
    }
}

/// Leptonica's rotation as the deskew uses it (tests: which way it turns).
#[cfg(test)]
pub fn rotate_like_deskew(page: &Gray, radians: f32) -> Gray {
    let pix = Pix::from_gray(page).expect("image");
    // SAFETY: as in `layout`; the result is read back within its bounds.
    unsafe {
        let r = Pix(lept::pixRotate(pix.0, radians, lept::L_ROTATE_AREA_MAP as i32, lept::L_BRING_IN_WHITE as i32, 0, 0));
        assert!(!r.0.is_null());
        let r8 = Pix(lept::pixConvertTo8(r.0, 0));
        let (w, h) = (lept::pixGetWidth(r8.0) as u32, lept::pixGetHeight(r8.0) as u32);
        let mut out = Gray::white(w, h);
        for y in 0..h {
            for x in 0..w {
                let mut v = 0u32;
                lept::pixGetPixel(r8.0, x as i32, y as i32, &mut v);
                out.data[(y * w + x) as usize] = v as u8;
            }
        }
        out
    }
}

/// Connected dark shapes of a glyph's size (specks and large blobs left
/// out): about the number of characters on the page.
fn glyph_shapes(pix: &Pix) -> u32 {
    // SAFETY: Leptonica owns what it returns; both are destroyed here.
    unsafe {
        let mut bin = Pix(lept::pixConvertTo1(pix.0, 128));
        if bin.0.is_null() {
            return 0;
        }
        let mut boxa = lept::pixConnCompBB(bin.0, 8);
        if boxa.is_null() {
            return 0;
        }
        let n = lept::boxaGetCount(boxa);
        let mut count = 0;
        for i in 0..n {
            let (mut x, mut y, mut w, mut h) = (0, 0, 0, 0);
            lept::boxaGetBoxGeometry(boxa, i, &mut x, &mut y, &mut w, &mut h);
            if (8..=150).contains(&h) && (2..=150).contains(&w) {
                count += 1;
            }
        }
        lept::boxaDestroy(&mut boxa);
        drop(std::mem::replace(&mut bin, Pix(std::ptr::null_mut())));
        count
    }
}
