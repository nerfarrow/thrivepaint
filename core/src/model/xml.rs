//! As much XML as 3MF and AMF need: one tag after the other, without building anything from them.
//! A large 3MF is more than 100 MB of it.

pub struct Tag<'a> {
    /// Without what stands before the colon.
    pub name: &'a [u8],
    attributes: &'a [u8],
    pub opens: bool,
    /// `<a/>` does both.
    pub closes: bool,
    /// What stands behind it, up to the next tag.
    pub text: &'a [u8],
}

pub struct Tags<'a> {
    d: &'a [u8],
}

pub fn tags(d: &[u8]) -> Tags<'_> {
    Tags { d }
}

fn local(n: &[u8]) -> &[u8] {
    n.rsplit(|b| *b == b':').next().unwrap_or(n)
}

impl<'a> Iterator for Tags<'a> {
    type Item = Tag<'a>;

    fn next(&mut self) -> Option<Tag<'a>> {
        loop {
            let at = self.d.iter().position(|b| *b == b'<')?;
            let d = &self.d[at + 1..];
            let skip = |end: &[u8]| d.windows(end.len()).position(|w| w == end).map(|i| &d[i + end.len()..]);
            if d.starts_with(b"!--") {
                self.d = skip(b"-->")?;
                continue;
            }
            if d.starts_with(b"![CDATA[") {
                self.d = skip(b"]]>")?;
                continue;
            }
            // A `>` inside quotes doesn't end it.
            let mut quote = 0;
            let end = d.iter().position(|b| {
                match *b {
                    b'"' | b'\'' if quote == 0 => quote = *b,
                    b if b == quote => quote = 0,
                    b'>' if quote == 0 => return true,
                    _ => {}
                }
                false
            })?;
            let (tag, rest) = (&d[..end], &d[end + 1..]);
            self.d = rest;
            if tag.starts_with(b"?") || tag.starts_with(b"!") {
                continue;
            }
            let text = &rest[..rest.iter().position(|b| *b == b'<').unwrap_or(rest.len())];
            if let Some(n) = tag.strip_prefix(b"/") {
                return Some(Tag { name: local(n.trim_ascii()), attributes: b"", opens: false, closes: true, text });
            }
            let closes = tag.ends_with(b"/");
            let tag = if closes { &tag[..tag.len() - 1] } else { tag };
            let n = tag.iter().position(|b| b.is_ascii_whitespace()).unwrap_or(tag.len());
            return Some(Tag { name: local(&tag[..n]), attributes: &tag[n..], opens: true, closes, text });
        }
    }
}

impl<'a> Tag<'a> {
    /// The names, without what stands before the colon, and what they are set to.
    pub fn attributes(&self) -> impl Iterator<Item = (&'a [u8], &'a [u8])> {
        let mut d = self.attributes;
        std::iter::from_fn(move || {
            let e = d.iter().position(|b| *b == b'=')?;
            let name = local(d[..e].trim_ascii());
            let rest = d[e + 1..].trim_ascii_start();
            let quote = *rest.first()?;
            let n = rest[1..].iter().position(|b| *b == quote)?;
            let v = &rest[1..1 + n];
            d = &rest[n + 2..];
            Some((name, v))
        })
    }

    pub fn get(&self, name: &str) -> Option<&'a [u8]> {
        self.attributes().find(|a| a.0 == name.as_bytes()).map(|a| a.1)
    }

    pub fn word(&self, name: &str) -> Option<&'a str> {
        std::str::from_utf8(self.get(name)?).ok()
    }

    pub fn whole(&self, name: &str) -> Option<u32> {
        self.word(name)?.trim().parse().ok()
    }
}

/// What stands for `<`, `&` and their like, put back.
pub fn plain(s: &str) -> String {
    s.replace("&lt;", "<").replace("&gt;", ">").replace("&quot;", "\"").replace("&apos;", "'").replace("&#10;", " ").replace("&amp;", "&")
}

/// Some programs write it with two bytes for each letter.
pub fn utf8(d: Vec<u8>) -> Vec<u8> {
    let wide = |big: bool| {
        let u: Vec<u16> = d[2..].chunks_exact(2).map(|c| if big { u16::from_be_bytes([c[0], c[1]]) } else { u16::from_le_bytes([c[0], c[1]]) }).collect();
        String::from_utf16_lossy(&u).into_bytes()
    };
    match d[..] {
        [0xff, 0xfe, ..] => wide(false),
        [0xfe, 0xff, ..] => wide(true),
        _ => d,
    }
}
