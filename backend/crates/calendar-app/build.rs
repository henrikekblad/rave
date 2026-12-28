// Tesseract is C++ (rave-search's `ocr`, through rave-app and rave-push):
// with the `ocr` feature this crate's test binaries link the C++ runtime
// (the static libtesseract does not say so itself), as rave-search's and
// rave-decode's do.
fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    if std::env::var_os("CARGO_FEATURE_OCR").is_some() {
        println!("cargo:rustc-link-arg=-lstdc++");
    }
}
