//! The colours of code: which part of a line is a word of the language, a text, a note and so on. How each of them looks is
//! up to the window.

use super::text::{Row, STEP};
use serde::{Deserialize, Serialize};
use std::sync::OnceLock;
use std::time::{Duration, Instant};
use syntect::parsing::{ParseState, Scope, ScopeStack, ScopeStackOp, SyntaxReference, SyntaxSet};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Class {
    #[default]
    Plain,
    Note,
    Text,
    Number,
    /// A word of the language itself.
    Word,
    Kind,
    Deed,
    /// The name of an element or a key.
    Name,
    Side,
    Head,
    Added,
    Removed,
}

/// So many letters of a class, one after the other.
pub type Colours = Vec<(u32, Class)>;

fn all() -> &'static SyntaxSet {
    static ALL: OnceLock<SyntaxSet> = OnceLock::new();
    ALL.get_or_init(two_face::syntax::extra_newlines)
}

/// The first that fits counts, so the special ones come before the others.
const CLASSES: &[(&str, Class)] = &[
    ("comment", Class::Note),
    ("punctuation.definition.comment", Class::Note),
    ("markup.inserted", Class::Added),
    ("markup.deleted", Class::Removed),
    ("meta.diff.header", Class::Note),
    ("meta.diff.range", Class::Kind),
    ("markup.heading", Class::Head),
    ("entity.name.section", Class::Head),
    ("markup.raw", Class::Text),
    ("markup.underline.link", Class::Text),
    ("constant.character.escape", Class::Number),
    ("constant.other.color", Class::Number),
    ("string.unquoted.plain", Class::Plain),
    ("support.type.property-name", Class::Name),
    ("string", Class::Text),

    ("constant", Class::Number),
    ("keyword.operator.word", Class::Word),
    ("keyword.operator", Class::Plain),
    ("keyword", Class::Word),
    ("storage.type.numeric", Class::Number),
    ("storage", Class::Word),
    ("entity.name.function", Class::Deed),
    ("support.function", Class::Deed),
    ("variable.function", Class::Deed),
    ("entity.name.tag", Class::Name),
    ("entity.other.attribute-name", Class::Side),
    ("entity.name.type", Class::Kind),
    ("entity.name.class", Class::Kind),
    ("entity.name.struct", Class::Kind),
    ("entity.name.enum", Class::Kind),
    ("entity.name.trait", Class::Kind),
    ("entity.name.namespace", Class::Kind),
    ("entity.other.inherited-class", Class::Kind),
    ("support.type", Class::Kind),
    ("support.class", Class::Kind),
    ("variable.language", Class::Word),
    ("variable.parameter", Class::Side),
];

fn class(stack: &ScopeStack) -> Class {
    static SCOPES: OnceLock<(Vec<(Scope, Class)>, Vec<Scope>)> = OnceLock::new();
    let (scopes, keys) = SCOPES.get_or_init(|| {
        let keys = ["meta.mapping.key", "meta.structure.dictionary.key"];
        (CLASSES.iter().filter_map(|(name, class)| Some((Scope::new(name).ok()?, *class))).collect(), keys.iter().filter_map(|k| Scope::new(k).ok()).collect())
    });
    // The innermost one that says something.
    let found = stack.scopes.iter().rev().find_map(|s| scopes.iter().find(|(of, _)| of.is_prefix_of(*s)).map(|f| f.1)).unwrap_or_default();
    // A key is written as a text too.
    if found == Class::Text && stack.scopes.iter().any(|s| keys.iter().any(|k| k.is_prefix_of(*s))) { Class::Name } else { found }
}

/// The few languages of Windows that the others lack, by a few rules.
struct Small {
    name: &'static str,
    endings: &'static [&'static str],
    note: &'static str,
    /// Around a note of several lines.
    block: Option<(&'static str, &'static str)>,
    /// Before the name of a value.
    value: Option<char>,
    words: &'static [&'static str],
}

static SMALL: [Small; 2] = [
    Small {
        name: "PowerShell",
        endings: &["ps1", "psm1", "psd1", "powershell", "pwsh"],
        note: "#",
        block: Some(("<#", "#>")),
        value: Some('$'),
        words: &[
            "begin", "break", "catch", "class", "continue", "data", "do", "dynamicparam", "else", "elseif", "end", "enum", "exit", "filter", "finally", "for", "foreach", "function", "hidden", "if", "in", "param", "process", "return",
            "static", "switch", "throw", "trap", "try", "until", "using", "while",
        ],
    },
    Small {
        name: "Visual Basic",
        endings: &["vb", "vbs", "bas", "vbnet"],
        note: "'",
        block: None,
        value: None,
        words: &[
            "and", "as", "byref", "byval", "call", "case", "catch", "class", "const", "dim", "do", "each", "else", "elseif", "end", "enum", "erase", "error", "exit", "false", "finally", "for", "friend", "function", "get", "goto", "if",
            "implements", "imports", "in", "inherits", "is", "let", "like", "loop", "me", "mod", "module", "mybase", "namespace", "new", "next", "not", "nothing", "null", "of", "on", "option", "optional", "or", "private", "property",
            "protected", "public", "redim", "resume", "return", "select", "set", "shared", "static", "step", "stop", "structure", "sub", "then", "throw", "to", "true", "try", "until", "using", "wend", "while", "with", "xor",
        ],
    },
];

impl Small {
    /// `inside` of a note of several lines.
    fn line(&self, line: &str, inside: &mut bool) -> Colours {
        let chars: Vec<char> = line.trim_end_matches('\n').chars().collect();
        let starts = |at: usize, what: &str| what.chars().enumerate().all(|(n, c)| chars.get(at + n) == Some(&c));
        let part = |c: &char| c.is_alphanumeric() || *c == '_';
        let run = |from: usize| chars[from..].iter().take_while(|c| part(c)).count();
        let mut out: Colours = Vec::new();
        let mut at = 0;
        while at < chars.len() {
            let c = chars[at];
            let (long, class) = match self.block {
                Some((_, end)) if *inside => {
                    let to = (at..chars.len()).find(|n| starts(*n, end));
                    *inside = to.is_none();
                    (to.map_or(chars.len(), |n| n + 2) - at, Class::Note)
                }
                Some((begin, _)) if starts(at, begin) => {
                    *inside = true;
                    (2, Class::Note)
                }
                _ if starts(at, self.note) => (chars.len() - at, Class::Note),
                _ if c == '"' || c == '\'' => {
                    let mut to = at + 1;
                    while to < chars.len() && chars[to] != c {
                        to += if chars[to] == '`' && self.value.is_some() { 2 } else { 1 };
                    }
                    ((to + 1).min(chars.len()) - at, Class::Text)
                }
                _ if Some(c) == self.value => {
                    let long = if chars.get(at + 1) == Some(&'{') { chars[at..].iter().position(|c| *c == '}').map_or(1, |n| n + 1) } else { 1 + chars[at + 1..].iter().take_while(|c| part(c) || **c == ':').count() };
                    (long, Class::Side)
                }
                _ if c.is_ascii_digit() => (chars[at..].iter().take_while(|c| part(c) || **c == '.').count(), Class::Number),
                _ if part(&c) => {
                    let mut long = run(at);
                    let word: String = chars[at..at + long].iter().collect::<String>().to_lowercase();
                    // The commands of PowerShell are two words with a line between them.
                    if self.value.is_some() && chars.get(at + long) == Some(&'-') && chars.get(at + long + 1).is_some_and(|c| c.is_alphabetic()) {
                        long += 1 + run(at + long + 1);
                        (long, Class::Deed)
                    } else {
                        (long, if self.words.contains(&word.as_str()) { Class::Word } else { Class::Plain })
                    }
                }
                // How two values are compared: `-eq`, `-not`.
                _ if c == '-' && self.value.is_some() && chars.get(at + 1).is_some_and(|c| c.is_alphabetic()) => (1 + run(at + 1), Class::Word),
                _ => (1, Class::Plain),
            };
            let long = long.max(1) as u32;
            match out.last_mut() {
                Some(last) if last.1 == class => last.0 += long,
                _ => out.push((long, class)),
            }
            at += long as usize;
        }
        out
    }
}

#[derive(Clone)]
enum State {
    Known { parse: ParseState, stack: ScopeStack },
    Small { of: &'static Small, inside: bool },
}

/// One language, and what was read of a file so far.
pub struct Language {
    name: &'static str,
    /// Before every so many rows. With gaps, where nobody has looked.
    marks: Vec<State>,
}

/// Longer lines are left without colours. They were written by programs, and would take long.
const LONG: usize = 4000;

impl Language {
    /// By the name of the file, its ending, or its first line.
    pub fn of(name: &str, first: &str) -> Option<Self> {
        let ending = super::kind::ending(name);
        let like = match ending.as_str() {
            "" | "txt" | "text" | "log" | "nfo" | "diz" | "asc" | "ans" | "srt" | "vtt" | "lrc" | "sub" | "csv" | "tsv" | "tab" => return Self::by_first(first).filter(|_| ending.is_empty()).or_else(|| Self::find(name)),
            // Some have another name for the same.
            "jsonc" | "json5" | "jsonl" | "ndjson" | "geojson" | "webmanifest" | "map" | "ipynb" => "json",
            "xaml" | "resx" | "csproj" | "vbproj" | "vcxproj" | "props" | "targets" | "slnx" | "plist" | "gpx" | "kml" | "xsd" | "atom" | "opml" => "xml",
            "mjs" | "cjs" => "js",
            "cts" => "ts",
            "cfg" | "conf" | "config" | "cnf" | "inf" | "reg" | "desktop" | "service" | "editorconfig" | "npmrc" | "url" | "gitmodules" | "prefs" => "ini",
            "mdx" | "mkd" => "md",
            "ino" => "cpp",
            "csx" => "cs",
            other => other,
        };
        Self::find(name).or_else(|| Self::find(like)).or_else(|| Self::by_first(first))
    }

    fn new(syntax: &'static SyntaxReference) -> Option<Self> {
        (syntax.name != "Plain Text").then(|| Self { name: &syntax.name, marks: vec![State::Known { parse: ParseState::new(syntax), stack: ScopeStack::new() }] })
    }

    fn by_first(line: &str) -> Option<Self> {
        all().find_syntax_by_first_line(line).and_then(Self::new)
    }

    /// By a name or an ending, as in the code of a page.
    pub fn find(name: &str) -> Option<Self> {
        let all = all();
        let end = super::kind::ending(name);
        let end = if end.is_empty() { name } else { &end };
        let small = end.to_lowercase();
        if let Some(of) = SMALL.iter().find(|s| s.endings.contains(&small.as_str())) {
            return Some(Self { name: of.name, marks: vec![State::Small { of, inside: false }] });
        }
        let syntax = all.find_syntax_by_extension(name).or_else(|| all.find_syntax_by_extension(end)).or_else(|| all.find_syntax_by_token(name))?;
        Self::new(syntax)
    }

    pub fn name(&self) -> &'static str {
        self.name
    }

    fn line(state: &mut State, line: &str) -> Colours {
        let (parse, stack) = match state {
            State::Known { parse, stack } => (parse, stack),
            State::Small { of, inside } => return of.line(line, inside),
        };
        let mut out: Colours = Vec::new();
        let mut add = |text: &str, class: Class| {
            let long = text.chars().filter(|c| *c != '\n').count() as u32;
            match out.last_mut() {
                _ if long == 0 => {}
                Some(last) if last.1 == class => last.0 += long,
                _ => out.push((long, class)),
            }
        };
        let Ok(parsed) = parse.parse_line(line, all()) else { return Vec::new() };
        let mut at = 0;
        for (to, op) in &parsed {
            let to = (*to).clamp(at, line.len());
            if to > at {
                add(&line[at..to], class(stack));
                at = to;
            }
            if stack.apply(op).is_err() && !matches!(op, ScopeStackOp::Noop) {
                return Vec::new();
            }
        }
        add(&line[at..], class(stack));
        out
    }

    /// The colours of each of these lines, which begin the text.
    pub fn whole(mut self, text: &str) -> Vec<Colours> {
        let Some(mut state) = self.marks.pop() else { return Vec::new() };
        text.lines().map(|l| if l.len() > LONG { Vec::new() } else { Self::line(&mut state, &format!("{l}\n")) }).collect()
    }

    /// The colours of some rows. `read` hands out rows of the text. What comes before them decides too, as in a note over many
    /// lines, so that is read first. Where this is too far, it begins shortly before them, which is right most of the time.
    pub fn rows<E>(&mut self, from: u32, count: u32, mut read: impl FnMut(u32, u32) -> Result<Vec<Row>, E>) -> Result<Vec<Colours>, E> {
        const PATIENCE: Duration = Duration::from_millis(400);
        let begun = Instant::now();
        let (step, last) = (STEP as usize, from as usize / STEP as usize);
        let near = |marks: &[State]| marks.len().min(last + 1) - 1;
        let mut at = near(&self.marks);
        let mut sure = true;
        if last - at > 400 {
            (at, sure) = (last.saturating_sub(2), false);
        }
        let mut state = if sure { self.marks[at].clone() } else { self.marks[0].clone() };
        let mut out = Vec::new();
        loop {
            if at < last && sure && begun.elapsed() > PATIENCE {
                (at, sure) = (last.saturating_sub(2).max(at), false);
                state = self.marks[0].clone();
            }
            let rows = read((at * step) as u32, STEP)?;
            for (n, row) in rows.iter().enumerate() {
                let colours = if row.first && row.last && row.text.len() <= LONG { Self::line(&mut state, &format!("{}\n", row.text)) } else { Vec::new() };
                if (at * step + n) as u32 >= from {
                    out.push(colours);
                    if out.len() as u32 >= count {
                        return Ok(out);
                    }
                }
            }
            if rows.len() < step {
                return Ok(out);
            }
            at += 1;
            if sure && at == self.marks.len() {
                self.marks.push(state.clone());
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn classes(name: &str, text: &str) -> Vec<(String, Class)> {
        let language = Language::of(name, text.lines().next().unwrap_or_default()).unwrap_or_else(|| panic!("{name} is not known"));
        let mut all = Vec::new();
        for (line, colours) in text.lines().zip(language.whole(text)) {
            let mut chars = line.chars();
            assert_eq!(colours.iter().map(|c| c.0).sum::<u32>() as usize, line.chars().count(), "{line}");
            all.extend(colours.into_iter().map(|(long, class)| (chars.by_ref().take(long as usize).collect::<String>().trim().to_owned(), class)));
        }
        all
    }

    fn has(name: &str, text: &str, what: &[(&str, Class)]) {
        let all = classes(name, text);
        for (word, class) in what {
            assert!(all.iter().any(|a| a.0 == *word && a.1 == *class), "{name}: {word} {class:?} in {all:?}");
        }
    }

    #[test]
    fn languages_are_known_and_have_their_colours() {
        use Class::*;
        has("a.rs", "// سلام\nfn main() { let a = \"text\"; 12 }", &[("// سلام", Note), ("fn", Word), ("main", Deed), ("\"text\"", Text), ("12", Number)]);
        has("a.py", "def go(a):\n    return None", &[("def", Word), ("go", Deed), ("return", Word), ("None", Number)]);
        has("a.json", "{\"key\": \"value\", \"b\": 12, \"c\": true}", &[("\"key\"", Name), ("\"value\"", Text), ("12", Number), ("true", Number)]);
        has("a.xml", "<a side=\"x\">words</a>", &[("a", Name), ("side", Side), ("\"x\"", Text)]);
        has("a.toml", "[part]\nkey = 1 # note", &[("1", Number), ("# note", Note)]);
        has("a.diff", "+new\n-old", &[("+new", Added), ("-old", Removed)]);
        has("run", "#!/bin/bash\n# note\necho a", &[("# note", Note)]);
        has("a.ps1", "<# one\ntwo #> if ($a -eq \"x`\"y\") { Get-Item 12 } # end", &[("<# one", Note), ("two #>", Note), ("if", Word), ("$a", Side), ("-eq", Word), ("\"x`\"y\"", Text), ("Get-Item", Deed), ("12", Number), ("# end", Note)]);
        has("a.vbs", "Dim a ' note", &[("Dim", Word), ("' note", Note)]);
        for name in ["a.ts", "a.tsx", "a.cs", "a.java", "a.kt", "a.go", "a.swift", "a.ps1", "a.bat", "a.sql", "a.yml", "a.ini", "a.css", "a.html", "a.php", "a.rb", "a.lua", "a.dart", "a.vue", "Dockerfile", "Makefile", "CMakeLists.txt", "a.reg", "a.vb", "a.zig", "a.r"] {
            assert!(Language::of(name, "").is_some(), "{name}");
        }
        assert!(Language::of("a.txt", "").is_none() && Language::of("README", "").is_none());
    }

    #[test]
    fn a_note_over_many_rows_goes_on_wherever_one_looks() {
        let line = |n: u32| match n { 50 => "/* it begins".to_owned(), 300 => "ends */ let a = 1;".to_owned(), n => format!("let b{n} = 2;") };
        let read = |from: u32, count: u32| Ok::<_, ()>((from..(from + count).min(1000)).map(|n| Row { line: n, first: true, last: true, text: line(n) }).collect());
        let mut language = Language::of("a.rs", "").unwrap();
        let there = language.rows(200, 5, read).unwrap();
        assert!(there.len() == 5 && there.iter().all(|c| c.len() == 1 && c[0].1 == Class::Note), "{there:?}");
        let after = language.rows(400, 3, read).unwrap();
        assert_eq!(after[0][0], (3, Class::Word));
        assert_eq!(language.rows(10, 1, read).unwrap()[0][0], (3, Class::Word));
        assert_eq!(language.rows(998, 50, read).unwrap().len(), 2);
    }
}
