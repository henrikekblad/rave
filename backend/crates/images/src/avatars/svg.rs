//! BIMI logos are SVG, a document format that can carry script, event
//! handlers and references to other resources. They are shown only through
//! `<img>` (where browsers run no script and load nothing else) and served
//! with `Content-Security-Policy: sandbox`, and on top of that the bytes are
//! rebuilt here from an allow-list close to BIMI's SVG Tiny Portable/Secure
//! profile: shapes, paths, gradients, text and plain styling. Everything else
//! (script, `foreignObject`, `image`, animation, filters, external `href`s,
//! `url()` other than `#fragment`, CSS image functions and absolute URLs,
//! event attributes, DTDs and entities) is dropped, and the result is
//! written out again rather than passed through, so nothing the parser
//! skipped can survive. `<use>` is limited ([`MAX_USES`], no copies of
//! copies) so a small logo cannot expand into a huge drawing.

use std::fmt::Write as _;

const SVG_NS: &str = "http://www.w3.org/2000/svg";
const XLINK_NS: &str = "http://www.w3.org/1999/xlink";
const XML_NS: &str = "http://www.w3.org/XML/1998/namespace";

/// Elements kept (with their allowed attributes and children).
const ELEMENTS: &[&str] = &[
    "svg", "g", "defs", "title", "desc", "path", "rect", "circle", "ellipse", "line", "polyline", "polygon",
    "linearGradient", "radialGradient", "stop", "use", "symbol", "clipPath", "mask", "text", "tspan", "style",
    "solidColor",
];

/// Attributes kept (no namespace, plus `xml:space`; `href` separately).
const ATTRIBUTES: &[&str] = &[
    "id", "class", "style", "d", "x", "y", "x1", "y1", "x2", "y2", "cx", "cy", "r", "rx", "ry", "fx", "fy",
    "width", "height", "points", "viewBox", "preserveAspectRatio", "version", "baseProfile", "transform",
    "fill", "fill-opacity", "fill-rule", "stroke", "stroke-width", "stroke-linecap", "stroke-linejoin",
    "stroke-miterlimit", "stroke-dasharray", "stroke-dashoffset", "stroke-opacity", "opacity", "color",
    "display", "visibility", "clip-path", "clip-rule", "mask", "gradientUnits", "gradientTransform",
    "spreadMethod", "offset", "stop-color", "stop-opacity", "solid-color", "solid-opacity", "clipPathUnits",
    "maskUnits", "maskContentUnits", "font-family", "font-size", "font-weight", "font-style", "text-anchor",
    "letter-spacing", "word-spacing", "dx", "dy", "rotate", "textLength", "lengthAdjust", "dominant-baseline",
    "alignment-baseline", "baseline-shift", "vector-effect", "shape-rendering", "overflow",
];

/// Largest document parsed (BIMI asks for at most 32 KB; avatars allow more).
pub const MAX_SVG_BYTES: usize = 256 * 1024;
const MAX_NODES: u32 = 20_000;
const MAX_DEPTH: usize = 64;
/// `<use>` elements kept at most (each one copies another part of the logo).
pub const MAX_USES: usize = 200;

/// The logo rebuilt from the allow-list, or None when it is not a usable SVG.
pub fn sanitize(bytes: &[u8]) -> Option<Vec<u8>> {
    if bytes.len() > MAX_SVG_BYTES {
        return None;
    }
    let text = std::str::from_utf8(bytes).ok()?;
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let lower = text.to_ascii_lowercase();
    if lower.contains("<!doctype") || lower.contains("<!entity") {
        return None;
    }
    let options = roxmltree::ParsingOptions { allow_dtd: false, nodes_limit: MAX_NODES };
    let doc = roxmltree::Document::parse_with_options(text, options).ok()?;
    let root = doc.root_element();
    if root.tag_name().name() != "svg" || root.tag_name().namespace() != Some(SVG_NS) {
        return None;
    }
    let uses = doc.descendants().filter(|n| is_use(*n)).count();
    if uses > MAX_USES {
        return None;
    }
    let mut out = String::with_capacity(text.len());
    write_element(root, &mut out, 0, true)?;
    (out.len() <= MAX_SVG_BYTES).then(|| out.into_bytes())
}

fn write_element(node: roxmltree::Node, out: &mut String, depth: usize, is_root: bool) -> Option<()> {
    if depth > MAX_DEPTH {
        return None;
    }
    let name = node.tag_name().name();
    out.push('<');
    out.push_str(name);
    if is_root {
        let _ = write!(out, " xmlns=\"{SVG_NS}\"");
    }
    for attr in node.attributes() {
        let (key, keep) = match attr.namespace() {
            None if ATTRIBUTES.contains(&attr.name()) => (attr.name().to_string(), safe_value(attr.value())),
            // References inside the document only (gradients, `use`).
            None | Some(XLINK_NS) if attr.name() == "href" => ("href".to_string(), is_fragment(attr.value())),
            Some(XML_NS) if attr.name() == "space" => ("xml:space".to_string(), true),
            _ => (String::new(), false),
        };
        if keep {
            let _ = write!(out, " {key}=\"{}\"", escape(attr.value()));
        }
    }
    out.push('>');
    if name == "style" {
        let css: String = node.children().filter(|c| c.is_text()).filter_map(|c| c.text()).collect();
        if safe_value(&css) {
            out.push_str(&escape(&css));
        }
    } else {
        for child in node.children() {
            if child.is_element() {
                if child.tag_name().namespace() == Some(SVG_NS)
                    && ELEMENTS.contains(&child.tag_name().name())
                    && !(is_use(child) && uses_a_use(child))
                {
                    write_element(child, out, depth + 1, false)?;
                }
            } else if child.is_text() && matches!(name, "text" | "tspan" | "title" | "desc") {
                out.push_str(&escape(child.text().unwrap_or("")));
            }
        }
    }
    let _ = write!(out, "</{name}>");
    Some(())
}

fn is_use(node: roxmltree::Node) -> bool {
    node.is_element() && node.tag_name().name() == "use" && node.tag_name().namespace() == Some(SVG_NS)
}

/// Whether a `<use>` points at a part of the document that holds a `<use>`
/// itself (or at an ancestor of its own): nested copies grow exponentially
/// (a "billion laughs" of shapes), so such a `<use>` is dropped.
fn uses_a_use(node: roxmltree::Node) -> bool {
    let href = node
        .attributes()
        .find(|a| a.name() == "href" && matches!(a.namespace(), None | Some(XLINK_NS)))
        .map(|a| a.value().trim());
    let Some(id) = href.and_then(|h| h.strip_prefix('#')) else { return false };
    let Some(target) = node.document().descendants().find(|n| n.is_element() && n.attribute("id") == Some(id)) else {
        return false;
    };
    target.descendants().any(is_use) || node.ancestors().any(|a| a == target)
}

fn is_fragment(value: &str) -> bool {
    let v = value.trim();
    v.len() > 1 && v.starts_with('#') && v[1..].chars().all(|c| c.is_ascii_alphanumeric() || "-_.:".contains(c))
}

/// CSS that loads something (besides `url()`, checked on its own) and
/// anything that looks like an absolute URL.
const LOADS: &[&str] = &[
    "javascript:", "expression(", "@import", "@font-face", "data:", "\\", "image-set(", "image(", "src(", "element(",
    "cross-fade(", "://",
];

/// No way out of the document in an attribute or style sheet: `url()` only to
/// a `#fragment`, and no imports, image functions (`image-set()`, `image()`,
/// `src()`, `element()`, `cross-fade()`), absolute URLs, script URLs or CSS
/// expressions.
fn safe_value(value: &str) -> bool {
    let lower: String = value.chars().filter(|c| !c.is_whitespace()).collect::<String>().to_ascii_lowercase();
    if LOADS.iter().any(|bad| lower.contains(bad)) {
        return false;
    }
    let mut rest = lower.as_str();
    while let Some(i) = rest.find("url(") {
        rest = &rest[i + 4..];
        let target = rest.trim_start_matches(['"', '\'']);
        if !target.starts_with('#') {
            return false;
        }
    }
    true
}

fn escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            c if c.is_control() && !matches!(c, '\n' | '\t' | '\r') => {}
            c => out.push(c),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::sanitize;

    fn clean(svg: &str) -> String {
        String::from_utf8(sanitize(svg.as_bytes()).expect("kept")).unwrap()
    }

    #[test]
    fn keeps_a_plain_logo() {
        let out = clean(
            r##"<?xml version="1.0"?><svg xmlns="http://www.w3.org/2000/svg" version="1.2" baseProfile="tiny-ps" viewBox="0 0 100 100"><title>Example</title><defs><linearGradient id="g"><stop offset="0" stop-color="#f00"/></linearGradient></defs><rect width="100" height="100" fill="url(#g)"/><circle cx="50" cy="50" r="20" style="fill:#fff"/></svg>"##,
        );
        assert!(out.starts_with(r#"<svg xmlns="http://www.w3.org/2000/svg""#), "{out}");
        assert!(out.contains(r#"baseProfile="tiny-ps""#));
        assert!(out.contains("<title>Example</title>"));
        assert!(out.contains(r##"fill="url(#g)""##));
        assert!(out.contains(r#"style="fill:#fff""#));
    }

    #[test]
    fn drops_script_handlers_and_outside_references() {
        let out = clean(concat!(
            r#"<svg xmlns="http://www.w3.org/2000/svg" xmlns:xlink="http://www.w3.org/1999/xlink" onload="alert(1)">"#,
            r#"<script>alert(1)</script>"#,
            r#"<foreignObject><div xmlns="http://www.w3.org/1999/xhtml">x</div></foreignObject>"#,
            r#"<image href="https://tracker.example/p.png"/>"#,
            r##"<use xlink:href="https://evil.example/a.svg#x"/><use href="#ok"/>"##,
            r#"<rect fill="url(https://evil.example/x)" onclick="x()" width="1"/>"#,
            r#"<style>@import url(https://evil.example/a.css); .a{fill:red}</style>"#,
            r#"<animate attributeName="href" to="javascript:alert(1)"/>"#,
            r#"<a href="javascript:alert(1)"><rect width="2"/></a>"#,
            r#"<rect style="background:url(https://x.example/y)" width="3"/>"#,
            r#"</svg>"#,
        ));
        for bad in ["script", "alert", "onload", "onclick", "foreignObject", "image", "evil", "tracker", "animate", "javascript", "x.example", "@import"] {
            assert!(!out.contains(bad), "{bad} in {out}");
        }
        assert!(out.contains(r##"<use href="#ok">"##), "{out}");
        assert!(out.contains("<style></style>"), "a style sheet that reaches out is emptied: {out}");
    }

    #[test]
    fn drops_css_that_loads_anything() {
        for css in [
            "background:image-set(\"https://t.example/a.png\" 1x)",
            "background:-webkit-image-set('//t.example/a.png' 1x)",
            "background:image('t.example/a.png')",
            "background:src(\"a.png\")",
            "background:element(#x)",
            "background:cross-fade(url(#a),url(#b),50%)",
            "fill:red;--x:https://t.example/",
            "mask: IMAGE - SET (\"a.png\" 1x)",
        ] {
            let attr = css.replace('"', "&quot;");
            let out = clean(&format!(r#"<svg xmlns="http://www.w3.org/2000/svg"><rect style="{attr}" width="1"/><style>.a{{{css}}}</style></svg>"#));
            assert!(!out.contains("style=\""), "attribute kept for {css}: {out}");
            assert!(out.contains("<style></style>"), "style sheet kept for {css}: {out}");
        }
        assert!(clean(r##"<svg xmlns="http://www.w3.org/2000/svg"><rect style="fill:url(#g);stroke:#000" width="1"/></svg>"##).contains("fill:url(#g)"));
    }

    #[test]
    fn limits_use_elements() {
        let svg = |uses: &str| format!(r##"<svg xmlns="http://www.w3.org/2000/svg"><defs><rect id="r" width="1" height="1"/></defs>{uses}</svg>"##);
        let ok = svg(&r##"<use href="#r"/>"##.repeat(super::MAX_USES));
        assert_eq!(clean(&ok).matches("<use").count(), super::MAX_USES);
        let too_many = svg(&r##"<use href="#r"/>"##.repeat(super::MAX_USES + 1));
        assert!(sanitize(too_many.as_bytes()).is_none());

        // A <use> of a part that holds a <use> (copies of copies) is dropped, as is one of its own ancestor.
        let out = clean(concat!(
            r##"<svg xmlns="http://www.w3.org/2000/svg" xmlns:xlink="http://www.w3.org/1999/xlink">"##,
            r##"<rect id="a" width="1"/>"##,
            r##"<g id="b"><use href="#a"/><use href="#a"/></g>"##,
            r##"<g id="c"><use xlink:href="#b"/></g>"##,
            r##"<g id="d"><use href="#d"/></g>"##,
            r##"</svg>"##,
        ));
        assert_eq!(out.matches("<use").count(), 2, "{out}");
        assert!(!out.contains("#b") && !out.contains("#d"), "{out}");
    }

    #[test]
    fn refuses_what_is_not_a_plain_svg() {
        assert!(sanitize(b"<html><body>x</body></html>").is_none());
        assert!(sanitize(b"<svg>no namespace</svg>").is_none());
        assert!(sanitize(b"not xml").is_none());
        let dtd = r#"<?xml version="1.0"?><!DOCTYPE svg [<!ENTITY a "aaaa">]><svg xmlns="http://www.w3.org/2000/svg">&a;</svg>"#;
        assert!(sanitize(dtd.as_bytes()).is_none());
        let big = format!(r#"<svg xmlns="http://www.w3.org/2000/svg"><desc>{}</desc></svg>"#, "x".repeat(super::MAX_SVG_BYTES));
        assert!(sanitize(big.as_bytes()).is_none(), "too large");
        assert!(sanitize(&[0xff, 0xfe, 0x00]).is_none(), "not UTF-8");
    }

    #[test]
    fn escapes_text_and_attribute_values() {
        let out = clean(r#"<svg xmlns="http://www.w3.org/2000/svg"><text x="1">a &lt;b&gt; &amp; "c"</text><desc id="q&quot;x">d</desc></svg>"#);
        assert!(out.contains("a &lt;b&gt; &amp; &quot;c&quot;"), "{out}");
        assert!(out.contains(r#"id="q&quot;x""#), "{out}");
    }
}
