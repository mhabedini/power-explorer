//! JSON and XML that programs wrote into one long line, with a line for each part. Nothing but the spaces changes.

/// Larger ones stay as they are.
pub const MOST: u64 = 128 << 20;
const IN: &str = "  ";

fn begin(out: &mut Vec<u8>, deep: usize) {
    out.push(b'\n');
    // Something that is nested deeper than anybody reads.
    (0..deep.min(200)).for_each(|_| out.extend(IN.as_bytes()));
}

/// Nothing for what is not JSON at all. What is only partly wrong keeps its signs.
pub fn json(text: &[u8]) -> Option<Vec<u8>> {
    let text = text.trim_ascii();
    if !matches!(text.first()?, b'{' | b'[') {
        return None;
    }
    let mut out = Vec::with_capacity(text.len() * 3 / 2);
    let (mut deep, mut at) = (0usize, 0);
    while at < text.len() {
        let c = text[at];
        at += 1;
        match c {
            b'"' => {
                let from = at - 1;
                while at < text.len() && text[at] != b'"' {
                    at += if text[at] == b'\\' { 2 } else { 1 };
                }
                at = (at + 1).min(text.len());
                out.extend(&text[from..at]);
            }
            b'{' | b'[' => {
                out.push(c);
                let rest = text[at..].trim_ascii_start();
                if rest.first() == Some(&(c + 2)) {
                    out.push(c + 2);
                    at = text.len() - rest.len() + 1;
                } else {
                    deep += 1;
                    begin(&mut out, deep);
                }
            }
            b'}' | b']' => {
                deep = deep.saturating_sub(1);
                begin(&mut out, deep);
                out.push(c);
            }
            b',' => {
                out.push(c);
                begin(&mut out, deep);
            }
            b':' => out.extend(b": "),
            // Several of them, one after the other.
            b'\n' if deep == 0 => out.push(c),
            c if c.is_ascii_whitespace() => {}
            c => out.push(c),
        }
    }
    Some(out)
}

pub fn xml(text: &[u8]) -> Option<Vec<u8>> {
    let text = text.trim_ascii();
    if text.first()? != &b'<' {
        return None;
    }
    let find = |from: usize, what: &[u8]| memchr::memmem::find(&text[from..], what).map_or(text.len(), |n| from + n + what.len());
    let mut out = Vec::with_capacity(text.len() * 3 / 2);
    let (mut deep, mut at) = (0usize, 0);
    // Words came last, so what follows them stays in their line.
    let mut words = false;
    // The element that was opened last is still open.
    let mut open = false;
    while at < text.len() {
        let from = at;
        if text[at] != b'<' {
            at = memchr::memchr(b'<', &text[at..]).map_or(text.len(), |n| at + n);
            let part = &text[from..at];
            // With a break in it, what is there only sets the elements apart.
            if !part.trim_ascii().is_empty() || !part.contains(&b'\n') && words {
                out.extend(part);
                words = true;
            }
            continue;
        }
        let rest = &text[at..];
        let plain = match () {
            _ if rest.starts_with(b"<!--") => { at = find(at, b"-->"); true }
            _ if rest.starts_with(b"<![CDATA[") => {
                at = find(at, b"]]>");
                out.extend(&text[from..at]);
                words = true;
                continue;
            }
            _ if rest.starts_with(b"<?") => { at = find(at, b"?>"); true }
            _ => {
                let mut quote = 0;
                while at < text.len() && (quote != 0 || text[at] != b'>') {
                    match text[at] {
                        c if c == quote => quote = 0,
                        c @ (b'"' | b'\'') if quote == 0 => quote = c,
                        _ => {}
                    }
                    at += 1;
                }
                at = (at + 1).min(text.len());
                rest.starts_with(b"<!")
            }
        };
        let part = &text[from..at];
        let ends = part.starts_with(b"</");
        if ends {
            deep = deep.saturating_sub(1);
        }
        if !words && !out.is_empty() && !(ends && open) {
            begin(&mut out, deep);
        }
        out.extend(part);
        words = words && !ends;
        open = !plain && !ends && !part.ends_with(b"/>");
        if open {
            deep += 1;
        }
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn json_gets_a_line_for_each_part() {
        let of = |text: &str| json(text.as_bytes()).map(|b| String::from_utf8(b).unwrap());
        assert_eq!(of(r#"{"a":[1,2.50,{}],"b, {":"x\"}","c":[ ]}"#).unwrap(), "{\n  \"a\": [\n    1,\n    2.50,\n    {}\n  ],\n  \"b, {\": \"x\\\"}\",\n  \"c\": []\n}");
        assert_eq!(of("{\"a\":1}\n{\"b\":2}").unwrap(), "{\n  \"a\": 1\n}\n{\n  \"b\": 2\n}");
        assert!(of("words").is_none() && of("").is_none());
        // Broken ones neither fall nor lose anything.
        for text in ["{\"a", "{]", "[\"\\", "}}}}", "{{{{"] {
            of(text);
        }
        assert!(of(&"[".repeat(100_000)).unwrap().len() < 50_000_000);
    }

    #[test]
    fn xml_gets_a_line_for_each_element() {
        let of = |text: &str| xml(text.as_bytes()).map(|b| String::from_utf8(b).unwrap());
        assert_eq!(of("<?xml version='1.0'?><a x='>'><b>some words</b><c/><!-- n --><d></d></a>").unwrap(), "<?xml version='1.0'?>\n<a x='>'>\n  <b>some words</b>\n  <c/>\n  <!-- n -->\n  <d></d>\n</a>");
        assert_eq!(of("<p>one <b>two</b> three</p>").unwrap(), "<p>one <b>two</b> three</p>");
        assert!(of("words").is_none());
        for text in ["<a", "<a x=\"", "</a></b>", "<!--", "<![CDATA["] {
            of(text);
        }
    }
}
