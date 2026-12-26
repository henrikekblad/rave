//! A reader of ASN.1 unaligned PER (X.691, the variant FCB is encoded in)
//! driven by a [`Schema`]: every type of the module is read, so what
//! follows a part Rave does not use is found too. Every length is checked
//! against the bits left before anything is read or kept, lengths that need
//! fragmentation (16K and more) are refused, and the values read, the
//! nesting and the integers' size are capped: damaged or hostile input
//! gives an error, never a panic or a large allocation.

use super::schema::{Schema, Ty};

/// Most values (of any kind) read from one barcode.
const MAX_VALUES: usize = 20_000;
/// Deepest nesting of types (a via station's routes are via stations).
const MAX_DEPTH: usize = 32;

/// A value read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Value<'s> {
    Bool(bool),
    Int(i64),
    Text(String),
    Bytes(Vec<u8>),
    /// An ENUMERATED's name; `None` for a value added in a later version.
    Enum(Option<&'s str>),
    List(Vec<Value<'s>>),
    /// A SEQUENCE's components that are present, in order.
    Seq(Vec<(&'s str, Value<'s>)>),
    /// A CHOICE's alternative; `None` for one added in a later version
    /// (skipped).
    Choice(Option<&'s str>, Box<Value<'s>>),
    /// What a later version added, skipped.
    Skipped,
}

impl<'s> Value<'s> {
    /// A SEQUENCE's component.
    pub fn get(&self, name: &str) -> Option<&Value<'s>> {
        match self {
            Value::Seq(f) => f.iter().find(|(n, _)| *n == name).map(|(_, v)| v),
            _ => None,
        }
    }

    pub fn int(&self, name: &str) -> Option<i64> {
        match self.get(name)? {
            Value::Int(i) => Some(*i),
            _ => None,
        }
    }

    pub fn text(&self, name: &str) -> Option<&str> {
        match self.get(name)? {
            Value::Text(t) => Some(t),
            _ => None,
        }
    }

    pub fn list(&self, name: &str) -> &[Value<'s>] {
        match self.get(name) {
            Some(Value::List(l)) => l,
            _ => &[],
        }
    }

    pub fn enumerated(&self, name: &str) -> Option<&'s str> {
        match self.get(name)? {
            Value::Enum(e) => *e,
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Error {
    /// The data ends early.
    Short,
    /// A length or number Rave does not read (fragmented, too large).
    TooLarge,
    /// Over [`MAX_VALUES`] or [`MAX_DEPTH`].
    TooMuch,
    /// The schema has no such type.
    Schema,
}

/// Bits, most significant first.
pub struct Bits<'a> {
    data: &'a [u8],
    pos: usize,
}

impl<'a> Bits<'a> {
    pub fn new(data: &'a [u8]) -> Self {
        Bits { data, pos: 0 }
    }

    pub fn left(&self) -> usize {
        self.data.len() * 8 - self.pos
    }

    pub fn bit(&mut self) -> Result<bool, Error> {
        let byte = *self.data.get(self.pos / 8).ok_or(Error::Short)?;
        let b = (byte >> (7 - self.pos % 8)) & 1 == 1;
        self.pos += 1;
        Ok(b)
    }

    /// `n` bits (at most 64) as a number.
    pub fn bits(&mut self, n: u32) -> Result<u64, Error> {
        if n > 64 {
            return Err(Error::TooLarge);
        }
        if (n as usize) > self.left() {
            return Err(Error::Short);
        }
        let mut v = 0u64;
        for _ in 0..n {
            v = (v << 1) | u64::from(self.bit()?);
        }
        Ok(v)
    }

    /// A whole number in `lo..=hi`: in as few bits as the range needs.
    pub fn constrained(&mut self, lo: i64, hi: i64) -> Result<i64, Error> {
        let range = (i128::from(hi) - i128::from(lo)) as u128;
        let n = 128 - range.leading_zeros();
        let v = self.bits(n)?;
        let v = i128::from(lo) + i128::from(v);
        if v > i128::from(hi) {
            return Err(Error::TooLarge);
        }
        Ok(v as i64)
    }

    /// An unconstrained length (count or octets): up to 16383; longer ones
    /// come in fragments, which no ticket needs.
    pub fn length(&mut self) -> Result<usize, Error> {
        if !self.bit()? {
            return Ok(self.bits(7)? as usize);
        }
        if !self.bit()? {
            return Ok(self.bits(14)? as usize);
        }
        Err(Error::TooLarge)
    }

    /// A "normally small" number (an extension's index, a bitmap's size).
    pub fn small(&mut self) -> Result<usize, Error> {
        if !self.bit()? {
            return Ok(self.bits(6)? as usize);
        }
        let len = self.length()?;
        if len == 0 || len > 2 {
            return Err(Error::TooLarge);
        }
        Ok(self.bits(len as u32 * 8)? as usize)
    }

    /// `n` octets.
    pub fn octets(&mut self, n: usize) -> Result<Vec<u8>, Error> {
        if n.saturating_mul(8) > self.left() {
            return Err(Error::Short);
        }
        (0..n).map(|_| self.bits(8).map(|b| b as u8)).collect()
    }

    /// Passes over `n` octets.
    fn skip(&mut self, n: usize) -> Result<(), Error> {
        if n.saturating_mul(8) > self.left() {
            return Err(Error::Short);
        }
        self.pos += n * 8;
        Ok(())
    }

    /// An open type (a later version's addition): its length, then passed over.
    fn skip_open(&mut self) -> Result<(), Error> {
        let n = self.length()?;
        self.skip(n)
    }
}

/// Reads one value of `ty`.
pub struct Reader<'s, 'a> {
    schema: &'s Schema,
    bits: Bits<'a>,
    values: usize,
}

impl<'s, 'a> Reader<'s, 'a> {
    pub fn new(schema: &'s Schema, data: &'a [u8]) -> Self {
        Reader { schema, bits: Bits::new(data), values: 0 }
    }

    /// The bits left after what was read (padding to a whole byte).
    pub fn left(&self) -> usize {
        self.bits.left()
    }

    /// A value of the module's type `name`.
    pub fn read(&mut self, name: &str) -> Result<Value<'s>, Error> {
        let ty = self.schema.0.get(name).ok_or(Error::Schema)?;
        self.value(ty, 0)
    }

    fn count(&mut self) -> Result<(), Error> {
        self.values += 1;
        if self.values > MAX_VALUES { Err(Error::TooMuch) } else { Ok(()) }
    }

    fn sized(&mut self, size: Option<(u32, u32)>) -> Result<usize, Error> {
        match size {
            Some((lo, hi)) if hi < 65_536 => Ok(self.bits.constrained(i64::from(lo), i64::from(hi))? as usize),
            Some(_) => Err(Error::TooLarge),
            None => self.bits.length(),
        }
    }

    fn value(&mut self, ty: &'s Ty, depth: usize) -> Result<Value<'s>, Error> {
        if depth > MAX_DEPTH {
            return Err(Error::TooMuch);
        }
        self.count()?;
        let b = &mut self.bits;
        Ok(match ty {
            Ty::Bool => Value::Bool(b.bit()?),
            Ty::Int(Some((lo, hi))) => Value::Int(b.constrained(*lo, *hi)?),
            Ty::Int(None) => {
                let n = b.length()?;
                if n == 0 || n > 8 {
                    return Err(Error::TooLarge);
                }
                let raw = b.bits(n as u32 * 8)?;
                // Two's complement in `n` octets.
                let shift = 64 - n as u32 * 8;
                Value::Int(((raw << shift) as i64) >> shift)
            }
            Ty::Ia5(size) => {
                let n = self.sized(*size)?;
                if n.saturating_mul(7) > self.bits.left() {
                    return Err(Error::Short);
                }
                let mut s = String::with_capacity(n);
                for _ in 0..n {
                    s.push(char::from(self.bits.bits(7)? as u8));
                }
                Value::Text(s)
            }
            Ty::Utf8 => {
                let n = b.length()?;
                Value::Text(String::from_utf8_lossy(&b.octets(n)?).into_owned())
            }
            Ty::Octets => {
                let n = b.length()?;
                Value::Bytes(b.octets(n)?)
            }
            Ty::Enum(names, ext) => {
                if *ext && b.bit()? {
                    b.small()?;
                    Value::Enum(None)
                } else {
                    if names.is_empty() {
                        return Err(Error::Schema);
                    }
                    let i = b.constrained(0, names.len() as i64 - 1)? as usize;
                    Value::Enum(names.get(i).map(String::as_str))
                }
            }
            Ty::SeqOf(item, size) => {
                let n = self.sized(*size)?;
                let mut out = Vec::new();
                for _ in 0..n {
                    out.push(self.value(item, depth + 1)?);
                }
                Value::List(out)
            }
            Ty::Seq(fields, ext) => {
                let extended = *ext && b.bit()?;
                let mut present = Vec::with_capacity(fields.len());
                for f in fields {
                    present.push(!f.optional || self.bits.bit()?);
                }
                let mut out = Vec::new();
                for (f, here) in fields.iter().zip(present) {
                    if here {
                        out.push((f.name.as_str(), self.value(&f.ty, depth + 1)?));
                    }
                }
                if extended {
                    let n = self.bits.small()? + 1;
                    let mut added = 0;
                    for _ in 0..n {
                        added += usize::from(self.bits.bit()?);
                    }
                    for _ in 0..added {
                        self.count()?;
                        self.bits.skip_open()?;
                    }
                }
                Value::Seq(out)
            }
            Ty::Choice(alts, ext) => {
                if *ext && b.bit()? {
                    b.small()?;
                    b.skip_open()?;
                    Value::Choice(None, Box::new(Value::Skipped))
                } else {
                    if alts.is_empty() {
                        return Err(Error::Schema);
                    }
                    let i = b.constrained(0, alts.len() as i64 - 1)? as usize;
                    let (name, ty) = alts.get(i).ok_or(Error::TooLarge)?;
                    Value::Choice(Some(name.as_str()), Box::new(self.value(ty, depth + 1)?))
                }
            }
            Ty::Ref(name) => {
                let ty = self.schema.0.get(name).ok_or(Error::Schema)?;
                self.values -= 1;
                return self.value(ty, depth + 1);
            }
        })
    }
}

/// What the tests encode their barcodes with: the same rules, written.
#[cfg(test)]
pub mod write {
    #[derive(Default)]
    pub struct Bits {
        pub bytes: Vec<u8>,
        n: usize,
    }

    impl Bits {
        pub fn bit(&mut self, b: bool) -> &mut Self {
            if self.n.is_multiple_of(8) {
                self.bytes.push(0);
            }
            if b {
                *self.bytes.last_mut().unwrap() |= 0x80 >> (self.n % 8);
            }
            self.n += 1;
            self
        }

        pub fn bits(&mut self, v: u64, n: u32) -> &mut Self {
            for i in (0..n).rev() {
                self.bit((v >> i) & 1 == 1);
            }
            self
        }

        pub fn constrained(&mut self, v: i64, lo: i64, hi: i64) -> &mut Self {
            assert!((lo..=hi).contains(&v));
            let range = (hi - lo) as u64;
            self.bits((v - lo) as u64, 64 - range.leading_zeros())
        }

        pub fn length(&mut self, n: usize) -> &mut Self {
            if n < 128 { self.bit(false).bits(n as u64, 7) } else { self.bit(true).bit(false).bits(n as u64, 14) }
        }

        pub fn int(&mut self, v: i64) -> &mut Self {
            let n = (1..=8).find(|n| { let shift = 64 - n * 8; (v << shift) >> shift == v }).unwrap();
            self.length(n as usize).bits(v as u64 & (u64::MAX >> (64 - n * 8)), n * 8)
        }

        pub fn ia5(&mut self, s: &str) -> &mut Self {
            self.length(s.len());
            for c in s.bytes() {
                self.bits(u64::from(c), 7);
            }
            self
        }

        pub fn utf8(&mut self, s: &str) -> &mut Self {
            self.length(s.len());
            for c in s.bytes() {
                self.bits(u64::from(c), 8);
            }
            self
        }

        /// `v` as the module's type `ty` (the tests' own encoder; panics on
        /// a value that does not fit, as a test should).
        pub fn value(&mut self, schema: &Schema, ty: &Ty, v: &Value) -> &mut Self {
            match (ty, v) {
                (Ty::Ref(r), v) => {
                    self.value(schema, &schema.0[r], v);
                }
                (Ty::Bool, Value::Bool(b)) => {
                    self.bit(*b);
                }
                (Ty::Int(Some((lo, hi))), Value::Int(i)) => {
                    self.constrained(*i, *lo, *hi);
                }
                (Ty::Int(None), Value::Int(i)) => {
                    self.int(*i);
                }
                (Ty::Ia5(size), Value::Text(s)) => {
                    match size {
                        Some((lo, hi)) => self.constrained(s.len() as i64, i64::from(*lo), i64::from(*hi)),
                        None => self.length(s.len()),
                    };
                    for c in s.bytes() {
                        self.bits(u64::from(c), 7);
                    }
                }
                (Ty::Utf8, Value::Text(s)) => {
                    self.utf8(s);
                }
                (Ty::Octets, Value::Bytes(b)) => {
                    self.length(b.len());
                    for c in b {
                        self.bits(u64::from(*c), 8);
                    }
                }
                (Ty::Enum(names, ext), Value::Enum(Some(n))) => {
                    if *ext {
                        self.bit(false);
                    }
                    let i = names.iter().position(|m| m == n).unwrap();
                    self.constrained(i as i64, 0, names.len() as i64 - 1);
                }
                (Ty::SeqOf(item, None), Value::List(l)) => {
                    self.length(l.len());
                    for v in l {
                        self.value(schema, item, v);
                    }
                }
                (Ty::Seq(fields, ext), Value::Seq(given)) => {
                    assert!(given.iter().all(|(n, _)| fields.iter().any(|f| f.name == *n)), "a component the type does not have: {given:?}");
                    if *ext {
                        self.bit(false);
                    }
                    let find = |name: &str| given.iter().find(|(n, _)| *n == name).map(|(_, v)| v);
                    for f in fields.iter().filter(|f| f.optional) {
                        self.bit(find(&f.name).is_some());
                    }
                    for f in fields {
                        match find(&f.name) {
                            Some(v) => {
                                self.value(schema, &f.ty, v);
                            }
                            None => assert!(f.optional, "{} is needed", f.name),
                        }
                    }
                }
                (Ty::Choice(alts, ext), Value::Choice(Some(name), v)) => {
                    if *ext {
                        self.bit(false);
                    }
                    let i = alts.iter().position(|(n, _)| n == name).unwrap();
                    self.constrained(i as i64, 0, alts.len() as i64 - 1);
                    self.value(schema, &alts[i].1, v);
                }
                (ty, v) => panic!("{v:?} is not a {ty:?}"),
            }
            self
        }
    }

    use super::{Schema, Ty, Value};
}

#[cfg(test)]
mod tests {
    use super::write;
    use super::*;

    fn schema() -> Schema {
        Schema::parse(
            r#"M DEFINITIONS AUTOMATIC TAGS ::= BEGIN
            T ::= SEQUENCE { a INTEGER (1..9) OPTIONAL, b INTEGER, c IA5String, d UTF8String OPTIONAL, e SEQUENCE OF E, f C, ... }
            E ::= ENUMERATED { zero (0), one (1), two (2), ... }
            C ::= CHOICE { x BOOLEAN, y IA5String (SIZE(1..2)), ... }
            R ::= SEQUENCE { r SEQUENCE OF R }
            END"#,
        )
        .unwrap()
    }

    fn sample(ext: bool) -> Vec<u8> {
        let mut w = write::Bits::default();
        // Extension bit, presence of a and d.
        w.bit(ext).bit(true).bit(true);
        w.constrained(7, 1, 9).int(-300).ia5("AB").utf8("Ö");
        w.length(2).bit(false).bits(2, 2).bit(true).small_zero();
        // f: y, "Q" (size 1..2: one bit).
        w.bit(false).bits(1, 1).bits(0, 1).bits(u64::from(b'Q'), 7);
        if ext {
            // One extension, present, two octets long.
            w.bit(false).bits(0, 6).bit(true).length(2).bits(0xffff, 16);
        }
        w.bytes
    }

    trait Small {
        fn small_zero(&mut self) -> &mut Self;
    }
    impl Small for write::Bits {
        /// A normally small 0 (an extension's index).
        fn small_zero(&mut self) -> &mut Self {
            self.bit(false).bits(0, 6)
        }
    }

    #[test]
    fn a_value_with_every_kind() {
        let s = schema();
        for ext in [false, true] {
            let data = sample(ext);
            let mut r = Reader::new(&s, &data);
            let v = r.read("T").unwrap();
            assert!(r.left() < 8, "all read");
            assert_eq!((v.int("a"), v.int("b"), v.text("c"), v.text("d")), (Some(7), Some(-300), Some("AB"), Some("Ö")));
            assert_eq!(v.list("e"), [Value::Enum(Some("two")), Value::Enum(None)]);
            assert_eq!(v.get("f"), Some(&Value::Choice(Some("y"), Box::new(Value::Text("Q".into())))));
        }
    }

    #[test]
    fn damaged_or_hostile_input_is_an_error() {
        let s = schema();
        let data = sample(true);
        for cut in 0..data.len() {
            assert!(Reader::new(&s, &data[..cut]).read("T").is_err(), "cut at {cut}");
        }
        // A list of 16383 empty lists of lists...: refused at the cap, not read on.
        let mut w = write::Bits::default();
        let mut deep = write::Bits::default();
        for _ in 0..40 {
            deep.length(1);
        }
        deep.length(0);
        assert_eq!(Reader::new(&s, &deep.bytes).read("R"), Err(Error::TooMuch));
        w.length(16_383);
        w.bytes.extend(std::iter::repeat_n(0, 16_383));
        assert_eq!(Reader::new(&s, &w.bytes).read("R"), Err(Error::TooMuch));
        // A fragmented length, a string longer than the data.
        assert_eq!(Bits::new(&[0xc0]).length(), Err(Error::TooLarge));
        let mut w = write::Bits::default();
        w.bit(false).bit(false).bit(false).int(1).length(100);
        assert_eq!(Reader::new(&s, &w.bytes).read("T"), Err(Error::Short));
        assert_eq!(Reader::new(&s, &[]).read("Nope"), Err(Error::Schema));
    }
}
