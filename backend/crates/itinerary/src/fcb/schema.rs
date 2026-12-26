//! The part of ASN.1 the UIC's FCB modules are written in, read from the
//! modules themselves (`asn/*.asn`, the UIC's own files): type assignments
//! of SEQUENCE (with OPTIONAL and DEFAULT components and the extension
//! marker), SEQUENCE OF, CHOICE, ENUMERATED, BOOLEAN, INTEGER with or
//! without a range, IA5String with or without a size, UTF8String and OCTET
//! STRING, and references to other types. Anything else is an error, so a
//! module that uses more is refused (by the tests) rather than misread.

use std::collections::HashMap;

/// A type.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Ty {
    Bool,
    /// `INTEGER`, with its range when it has one.
    Int(Option<(i64, i64)>),
    /// `IA5String`, with its size range when it has one.
    Ia5(Option<(u32, u32)>),
    Utf8,
    Octets,
    /// The names in the order of their numbers, and whether it is extensible.
    Enum(Vec<String>, bool),
    /// `SEQUENCE OF`, with its size range when it has one.
    SeqOf(Box<Ty>, Option<(u32, u32)>),
    Seq(Vec<Field>, bool),
    Choice(Vec<(String, Ty)>, bool),
    Ref(String),
}

/// A component of a SEQUENCE.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Field {
    pub name: String,
    pub ty: Ty,
    /// OPTIONAL or DEFAULT: it has a presence bit.
    pub optional: bool,
}

/// A module's types by name.
#[derive(Debug, Clone, Default)]
pub struct Schema(pub HashMap<String, Ty>);

#[derive(Debug, Clone, PartialEq, Eq)]
enum Tok {
    Word(String),
    Num(i64),
    Str,
    Punct(&'static str),
}

fn tokens(src: &str) -> Result<Vec<Tok>, String> {
    let b = src.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i < b.len() {
        let c = b[i];
        if c.is_ascii_whitespace() {
            i += 1;
        } else if b[i..].starts_with(b"--") {
            // A comment ends at the next `--` or the end of the line.
            i += 2;
            while i < b.len() && b[i] != b'\n' && !b[i..].starts_with(b"--") {
                i += 1;
            }
            if b[i..].starts_with(b"--") {
                i += 2;
            }
        } else if b[i..].starts_with(b"/*") {
            i = src[i + 2..].find("*/").map(|e| i + 2 + e + 2).ok_or("unterminated comment")?;
        } else if c == b'"' {
            i = src[i + 1..].find('"').map(|e| i + 1 + e + 1).ok_or("unterminated string")?;
            out.push(Tok::Str);
        } else if c.is_ascii_digit() || (c == b'-' && b.get(i + 1).is_some_and(u8::is_ascii_digit)) {
            let start = i;
            i += 1;
            while i < b.len() && b[i].is_ascii_digit() {
                i += 1;
            }
            out.push(Tok::Num(src[start..i].parse().map_err(|_| "number out of range")?));
        } else if c.is_ascii_alphabetic() {
            let start = i;
            while i < b.len() && (b[i].is_ascii_alphanumeric() || (b[i] == b'-' && b.get(i + 1).is_some_and(u8::is_ascii_alphanumeric))) {
                i += 1;
            }
            out.push(Tok::Word(src[start..i].to_string()));
        } else {
            let p = ["::=", "...", "..", "{", "}", "(", ")", ",", "[[", "]]", "|"].into_iter().find(|p| b[i..].starts_with(p.as_bytes())).ok_or_else(|| format!("unexpected {:?}", c as char))?;
            out.push(Tok::Punct(p));
            i += p.len();
        }
    }
    Ok(out)
}

struct Parser {
    toks: Vec<Tok>,
    at: usize,
}

impl Parser {
    fn peek(&self) -> Option<&Tok> {
        self.toks.get(self.at)
    }

    fn next(&mut self) -> Result<Tok, String> {
        let t = self.toks.get(self.at).cloned().ok_or("unexpected end")?;
        self.at += 1;
        Ok(t)
    }

    fn is(&self, p: &str) -> bool {
        matches!(self.peek(), Some(Tok::Punct(q)) if *q == p) || matches!(self.peek(), Some(Tok::Word(w)) if w == p)
    }

    fn eat(&mut self, p: &str) -> bool {
        let yes = self.is(p);
        if yes {
            self.at += 1;
        }
        yes
    }

    fn expect(&mut self, p: &str) -> Result<(), String> {
        if self.eat(p) { Ok(()) } else { Err(format!("expected {p}, found {:?}", self.peek())) }
    }

    fn word(&mut self) -> Result<String, String> {
        match self.next()? {
            Tok::Word(w) => Ok(w),
            t => Err(format!("expected a name, found {t:?}")),
        }
    }

    fn num(&mut self) -> Result<i64, String> {
        match self.next()? {
            Tok::Num(n) => Ok(n),
            t => Err(format!("expected a number, found {t:?}")),
        }
    }

    /// `(lo..hi)` or `(n)`, after the `(`, through the `)`.
    fn range(&mut self) -> Result<(i64, i64), String> {
        let lo = self.num()?;
        let hi = if self.eat("..") { self.num()? } else { lo };
        self.expect(")")?;
        if lo > hi {
            return Err("empty range".into());
        }
        Ok((lo, hi))
    }

    /// `SIZE(lo..hi)` after the `(`, through both `)`.
    fn size(&mut self) -> Result<(u32, u32), String> {
        self.expect("SIZE")?;
        self.expect("(")?;
        let (lo, hi) = self.range()?;
        self.expect(")")?;
        let fit = |n: i64| u32::try_from(n).map_err(|_| "size out of range".to_string());
        Ok((fit(lo)?, fit(hi)?))
    }

    fn ty(&mut self) -> Result<Ty, String> {
        let w = self.word()?;
        Ok(match w.as_str() {
            "BOOLEAN" => Ty::Bool,
            "INTEGER" => Ty::Int(if self.eat("(") { Some(self.range()?) } else { None }),
            "IA5String" => Ty::Ia5(if self.eat("(") { Some(self.size()?) } else { None }),
            "UTF8String" => Ty::Utf8,
            "OCTET" => {
                self.expect("STRING")?;
                Ty::Octets
            }
            "ENUMERATED" => {
                self.expect("{")?;
                let (mut items, mut ext, mut n) = (Vec::new(), false, 0i64);
                loop {
                    if self.eat("...") {
                        ext = true;
                    } else {
                        let name = self.word()?;
                        if self.eat("(") {
                            n = self.range()?.0;
                        }
                        items.push((n, name));
                        n += 1;
                    }
                    if self.eat("}") {
                        break;
                    }
                    self.expect(",")?;
                }
                items.sort();
                Ty::Enum(items.into_iter().map(|(_, n)| n).collect(), ext)
            }
            "SEQUENCE" if self.is("{") => {
                self.at += 1;
                let (mut fields, mut ext) = (Vec::new(), false);
                if !self.eat("}") {
                    loop {
                        if self.eat("...") {
                            ext = true;
                        } else {
                            if ext {
                                return Err("components after the extension marker are not read".into());
                            }
                            let name = self.word()?;
                            let ty = self.ty()?;
                            let optional = if self.eat("OPTIONAL") {
                                true
                            } else if self.eat("DEFAULT") {
                                self.next()?;
                                true
                            } else {
                                false
                            };
                            fields.push(Field { name, ty, optional });
                        }
                        if self.eat("}") {
                            break;
                        }
                        self.expect(",")?;
                    }
                }
                Ty::Seq(fields, ext)
            }
            "SEQUENCE" => {
                let size = if self.eat("(") { Some(self.size()?) } else if self.is("SIZE") { return Err("SIZE without parentheses".into()) } else { None };
                self.expect("OF")?;
                Ty::SeqOf(Box::new(self.ty()?), size)
            }
            "CHOICE" => {
                self.expect("{")?;
                let (mut alts, mut ext) = (Vec::new(), false);
                loop {
                    if self.eat("...") {
                        ext = true;
                    } else {
                        if ext {
                            return Err("alternatives after the extension marker are not read".into());
                        }
                        let name = self.word()?;
                        alts.push((name, self.ty()?));
                    }
                    if self.eat("}") {
                        break;
                    }
                    self.expect(",")?;
                }
                Ty::Choice(alts, ext)
            }
            w if w.starts_with(|c: char| c.is_ascii_uppercase()) => {
                if self.is("(") {
                    return Err(format!("a constraint on {w} is not read"));
                }
                Ty::Ref(w.to_string())
            }
            w => return Err(format!("type {w} is not read")),
        })
    }
}

impl Schema {
    /// Reads a module's type assignments (after `BEGIN`, up to `END`).
    pub fn parse(src: &str) -> Result<Schema, String> {
        let toks = tokens(src)?;
        let begin = toks.iter().position(|t| matches!(t, Tok::Word(w) if w == "BEGIN")).ok_or("no BEGIN")?;
        let mut p = Parser { toks, at: begin + 1 };
        let mut types = HashMap::new();
        loop {
            let name = p.word()?;
            if name == "END" {
                break;
            }
            p.expect("::=").map_err(|e| format!("{name}: {e}"))?;
            let ty = p.ty().map_err(|e| format!("{name}: {e}"))?;
            if types.insert(name.clone(), ty).is_some() {
                return Err(format!("{name} twice"));
            }
        }
        let schema = Schema(types);
        schema.check()?;
        Ok(schema)
    }

    /// Every reference names a type of the module.
    fn check(&self) -> Result<(), String> {
        fn walk(s: &Schema, t: &Ty) -> Result<(), String> {
            match t {
                Ty::Ref(r) if !s.0.contains_key(r) => Err(format!("no type {r}")),
                Ty::SeqOf(t, _) => walk(s, t),
                Ty::Seq(fields, _) => fields.iter().try_for_each(|f| walk(s, &f.ty)),
                Ty::Choice(alts, _) => alts.iter().try_for_each(|(_, t)| walk(s, t)),
                _ => Ok(()),
            }
        }
        self.0.values().try_for_each(|t| walk(self, t))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_small_module() {
        let s = Schema::parse(
            r#"M DEFINITIONS AUTOMATIC TAGS ::= BEGIN -- a comment --
            T ::= SEQUENCE { a INTEGER (1..9) OPTIONAL, -- to the end of the line
              b IA5String (SIZE(3)) DEFAULT "EUR", c SEQUENCE OF U, d CHOICE { x BOOLEAN, y UTF8String, ... }, ... }
            U ::= ENUMERATED { one (1), zero (0), ... }
            END"#,
        )
        .unwrap();
        let Ty::Seq(fields, true) = &s.0["T"] else { panic!() };
        assert_eq!(fields.iter().map(|f| (f.name.as_str(), f.optional)).collect::<Vec<_>>(), [("a", true), ("b", true), ("c", false), ("d", false)]);
        assert_eq!(fields[0].ty, Ty::Int(Some((1, 9))));
        assert_eq!(fields[1].ty, Ty::Ia5(Some((3, 3))));
        assert_eq!(fields[2].ty, Ty::SeqOf(Box::new(Ty::Ref("U".into())), None));
        assert_eq!(s.0["U"], Ty::Enum(vec!["zero".into(), "one".into()], true));
    }

    #[test]
    fn what_is_not_read_is_refused() {
        for src in [
            "M DEFINITIONS ::= BEGIN T ::= REAL END",
            "M DEFINITIONS ::= BEGIN T ::= SEQUENCE { a V } END",
            "M DEFINITIONS ::= BEGIN T ::= SEQUENCE { a BOOLEAN, ..., b BOOLEAN } END",
            "M DEFINITIONS ::= BEGIN T ::= INTEGER (9..1) END",
            "M DEFINITIONS ::= BEGIN T ::= BIT STRING END",
            "M DEFINITIONS ::= BEGIN T ::= SEQUENCE { a BOOLEAN ",
        ] {
            assert!(Schema::parse(src).is_err(), "{src}");
        }
    }
}
