// Tesseract is C++: with the `ocr` feature (rave-decode's, which this crate
// links through rave-push) this crate's test binaries link the C++ runtime
// (the static libtesseract does not say so itself), as rave-decode's and
// rave-push's do. The server's build.rs does the same for its binary.
fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    if std::env::var_os("CARGO_FEATURE_OCR").is_some() {
        println!("cargo:rustc-link-arg=-lstdc++");
    }
}
