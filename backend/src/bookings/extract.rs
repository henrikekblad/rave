//! schema.org data in a mail's HTML: JSON-LD (`<script type="application/ld+json">`)
//! and microdata (`itemscope` / `itemtype` / `itemprop`), both as JSON
//! objects of the same shape (`@type` plus the properties), for
//! [`super::normalize`]. Read with html5ever's tokenizer and a small tree of
//! the elements: no script runs, nothing is fetched.

use std::cell::RefCell;

use html5ever::tokenizer::states::RawKind;
use html5ever::tokenizer::{BufferQueue, Tag, TagKind, Token, TokenSink, TokenSinkResult, Tokenizer, TokenizerOpts};
use serde_json::{Map, Value};

/// Most HTML read (bytes); the data sits near the top of booking mail.
const MAX_HTML: usize = 2 * 1024 * 1024;
/// Most JSON-LD blocks and microdata items taken from one mail.
const MAX_ITEMS: usize = 50;
/// Deepest nesting of microdata items followed.
const MAX_DEPTH: usize = 12;
/// Deepest nesting of elements kept open: deeper ones are added to the
/// element at this depth without being opened, so the tree (and the
/// recursion over it, and the search for an end tag's element) stays
/// bounded however a mail nests its tags.
const MAX_OPEN: usize = 256;
/// Longest text value kept from microdata (characters).
const MAX_TEXT: usize = 2000;
/// Most names taken from one `itemprop` (it may list several for the same
/// value; real mail names one or two).
const MAX_NAMES: usize = 4;
/// Most values built from one mail's microdata: items and texts, a value
/// given to several names counted once per name. A value nested in items
/// that each give it several names would otherwise be copied once per
/// combination of names (ten names at twelve levels: 10^12 copies from a
/// few hundred bytes of HTML); past this the rest is left out.
const MAX_VALUES: usize = 10_000;

/// Void elements: never have children or an end tag.
const VOID: &[&str] = &["area", "base", "br", "col", "embed", "hr", "img", "input", "link", "meta", "param", "source", "track", "wbr"];

#[derive(Default)]
struct Element {
    name: String,
    attrs: Vec<(String, String)>,
    children: Vec<Child>,
}

enum Child {
    Element(usize),
    Text(String),
}

impl Element {
    fn attr(&self, name: &str) -> Option<&str> {
        self.attrs.iter().find(|(k, _)| k == name).map(|(_, v)| v.as_str())
    }
}

#[derive(Default)]
struct Tree {
    /// `elements[0]` is the document.
    elements: Vec<Element>,
    /// Open elements (indexes), the document at the bottom.
    open: Vec<usize>,
    /// JSON-LD blocks' text.
    json_ld: Vec<String>,
    /// Inside a `<script>` or `<style>`: `Some(true)` for a JSON-LD block
    /// being read, `Some(false)` for text left out.
    raw: Option<bool>,
    any_itemscope: bool,
}

impl Tree {
    fn new() -> Self {
        Tree { elements: vec![Element::default()], open: vec![0], ..Default::default() }
    }

    fn current(&self) -> usize {
        *self.open.last().unwrap_or(&0)
    }

    fn start(&mut self, tag: &Tag) -> TokenSinkResult<()> {
        let name = tag.name.to_string();
        let attrs: Vec<(String, String)> = tag.attrs.iter().map(|a| (a.name.local.to_string(), a.value.to_string())).collect();
        if attrs.iter().any(|(k, _)| k == "itemscope") {
            self.any_itemscope = true;
        }
        let raw = match name.as_str() {
            "script" => {
                let json_ld = self.json_ld.len() < MAX_ITEMS
                    && attrs.iter().any(|(k, v)| k == "type" && v.trim().eq_ignore_ascii_case("application/ld+json"));
                if json_ld {
                    self.json_ld.push(String::new());
                }
                // A script's or style sheet's text is never part of a value.
                self.raw = Some(json_ld);
                return TokenSinkResult::RawData(RawKind::ScriptData);
            }
            "style" => {
                self.raw = Some(false);
                return TokenSinkResult::RawData(RawKind::Rawtext);
            }
            "xmp" | "iframe" | "noembed" | "noframes" => Some(RawKind::Rawtext),
            "title" | "textarea" => Some(RawKind::Rcdata),
            _ => None,
        };
        let index = self.elements.len();
        self.elements.push(Element { name: name.clone(), attrs, children: Vec::new() });
        let parent = self.current();
        self.elements[parent].children.push(Child::Element(index));
        if !(tag.self_closing || VOID.contains(&name.as_str())) && self.open.len() < MAX_OPEN {
            self.open.push(index);
        }
        match raw {
            Some(kind) => TokenSinkResult::RawData(kind),
            None => TokenSinkResult::Continue,
        }
    }

    fn end(&mut self, tag: &Tag) {
        if matches!(&*tag.name, "script" | "style") {
            self.raw = None;
            return;
        }
        // Closes the nearest open element of that name (and what it left
        // open: `<td>`s, `<p>`s); an end tag with none open is ignored.
        if let Some(at) = self.open.iter().rposition(|&i| i != 0 && self.elements[i].name == *tag.name) {
            self.open.truncate(at);
        }
    }

    fn text(&mut self, text: &str) {
        match self.raw {
            Some(true) => {
                if let Some(block) = self.json_ld.last_mut() {
                    block.push_str(text);
                }
                return;
            }
            Some(false) => return,
            None => {}
        }
        let current = self.current();
        match self.elements[current].children.last_mut() {
            Some(Child::Text(t)) => t.push_str(text),
            _ => self.elements[current].children.push(Child::Text(text.to_string())),
        }
    }
}

struct Sink(RefCell<Tree>);

impl TokenSink for Sink {
    type Handle = ();

    fn process_token(&self, token: Token, _line: u64) -> TokenSinkResult<()> {
        let mut tree = self.0.borrow_mut();
        match token {
            Token::TagToken(tag) => match tag.kind {
                TagKind::StartTag => return tree.start(&tag),
                TagKind::EndTag => tree.end(&tag),
            },
            Token::CharacterTokens(text) => tree.text(&text),
            _ => {}
        }
        TokenSinkResult::Continue
    }
}

fn tokenize(html: &str) -> Tree {
    let mut end = html.len().min(MAX_HTML);
    while !html.is_char_boundary(end) {
        end -= 1;
    }
    let sink = Sink(RefCell::new(Tree::new()));
    let tokenizer = Tokenizer::new(sink, TokenizerOpts::default());
    let queue = BufferQueue::default();
    queue.push_back(html[..end].into());
    let _ = tokenizer.feed(&queue);
    tokenizer.end();
    tokenizer.sink.0.into_inner()
}

/// The schema.org objects in `html`: each JSON-LD block's top-level objects
/// (a list, or an `@graph`, gives several) and each top-level microdata item.
pub fn schema_objects(html: &str) -> Vec<Value> {
    let tree = tokenize(html);
    let mut out = Vec::new();
    for block in &tree.json_ld {
        let Some(value) = parse_json_ld(block) else { continue };
        push_objects(value, &mut out);
    }
    if tree.any_itemscope {
        let mut budget = MAX_VALUES;
        microdata(&tree, 0, &mut out, &mut budget);
    }
    out.truncate(MAX_ITEMS);
    out
}

fn push_objects(value: Value, out: &mut Vec<Value>) {
    match value {
        Value::Array(list) => {
            for v in list {
                push_objects(v, out);
            }
        }
        Value::Object(mut map) => match map.remove("@graph") {
            Some(graph) => push_objects(graph, out),
            None => out.push(Value::Object(map)),
        },
        _ => {}
    }
}

/// A JSON-LD block, also as some senders write it: in an HTML comment, with
/// its quotes as `&quot;`, or with commas before a closing bracket.
fn parse_json_ld(block: &str) -> Option<Value> {
    let text = block.trim().trim_start_matches("<!--").trim_end_matches("-->").trim();
    if let Ok(v) = serde_json::from_str(text) {
        return Some(v);
    }
    let text = text.replace("&quot;", "\"").replace("&amp;", "&");
    static TRAILING: std::sync::LazyLock<regex::Regex> =
        std::sync::LazyLock::new(|| regex::Regex::new(r",(\s*[}\]])").expect("valid regex"));
    serde_json::from_str(&TRAILING.replace_all(&text, "$1")).ok()
}

/// Top-level items (`itemscope` without `itemprop`) at or below `at`.
/// `budget`: values still to be built ([`MAX_VALUES`]).
fn microdata(tree: &Tree, at: usize, out: &mut Vec<Value>, budget: &mut usize) {
    for child in &tree.elements[at].children {
        let Child::Element(i) = *child else { continue };
        if out.len() >= MAX_ITEMS || *budget == 0 {
            return;
        }
        let el = &tree.elements[i];
        if el.attr("itemscope").is_some() && el.attr("itemprop").is_none() {
            out.push(item(tree, i, 0, budget));
        } else {
            microdata(tree, i, out, budget);
        }
    }
}

/// The item of the `itemscope` element `at`: its type and its properties.
fn item(tree: &Tree, at: usize, depth: usize, budget: &mut usize) -> Value {
    *budget = budget.saturating_sub(1);
    let mut map = Map::new();
    if let Some(t) = tree.elements[at].attr("itemtype").and_then(|t| t.split_whitespace().next()) {
        map.insert("@type".to_string(), Value::String(t.to_string()));
    }
    if depth < MAX_DEPTH {
        properties(tree, at, depth, &mut map, budget);
    }
    Value::Object(map)
}

/// How many values (objects, lists, texts) `v` is made of.
fn size(v: &Value) -> usize {
    match v {
        Value::Object(m) => 1 + m.values().map(size).sum::<usize>(),
        Value::Array(l) => 1 + l.iter().map(size).sum::<usize>(),
        _ => 1,
    }
}

/// The properties under `at`, not those of items nested in it. Each value
/// is built once and counted against `budget` for every name it is given
/// (at most [`MAX_NAMES`]); with the budget spent nothing more is added.
fn properties(tree: &Tree, at: usize, depth: usize, map: &mut Map<String, Value>, budget: &mut usize) {
    for child in &tree.elements[at].children {
        if *budget == 0 {
            return;
        }
        let Child::Element(i) = *child else { continue };
        let el = &tree.elements[i];
        let scoped = el.attr("itemscope").is_some();
        if let Some(names) = el.attr("itemprop") {
            let value = if scoped {
                item(tree, i, depth + 1, budget)
            } else {
                *budget = budget.saturating_sub(1);
                Value::String(property_value(tree, i))
            };
            // The first name takes the value as built (counted above); each
            // further one a copy, counted in full.
            let cost = size(&value);
            for (n, name) in names.split_whitespace().take(MAX_NAMES).enumerate() {
                if n > 0 {
                    if *budget < cost {
                        break;
                    }
                    *budget -= cost;
                }
                add(map, name, value.clone());
            }
        }
        if !scoped {
            properties(tree, i, depth, map, budget);
        }
    }
}

fn add(map: &mut Map<String, Value>, name: &str, value: Value) {
    match map.get_mut(name) {
        None => {
            map.insert(name.to_string(), value);
        }
        Some(Value::Array(list)) => list.push(value),
        Some(existing) => {
            let first = existing.take();
            *existing = Value::Array(vec![first, value]);
        }
    }
}

/// A property's value as microdata defines it, preferring a `content`
/// attribute on any element (as many senders write it).
fn property_value(tree: &Tree, at: usize) -> String {
    let el = &tree.elements[at];
    if let Some(c) = el.attr("content") {
        return c.trim().to_string();
    }
    let attr = match el.name.as_str() {
        "audio" | "embed" | "iframe" | "img" | "source" | "track" | "video" => Some("src"),
        "a" | "area" | "link" => Some("href"),
        "object" => Some("data"),
        "data" | "meter" => Some("value"),
        "time" => Some("datetime"),
        _ => None,
    };
    if let Some(v) = attr.and_then(|a| el.attr(a)) {
        return v.trim().to_string();
    }
    let mut text = String::new();
    text_content(tree, at, &mut text);
    let collapsed = text.split_whitespace().collect::<Vec<_>>().join(" ");
    collapsed.chars().take(MAX_TEXT).collect()
}

fn text_content(tree: &Tree, at: usize, out: &mut String) {
    for child in &tree.elements[at].children {
        if out.len() > MAX_TEXT * 4 {
            return;
        }
        match child {
            Child::Text(t) => out.push_str(t),
            Child::Element(i) => {
                if tree.elements[*i].name == "br" {
                    out.push(' ');
                }
                text_content(tree, *i, out);
            }
        }
    }
}
