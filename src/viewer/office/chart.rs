//! Charts of Office, as the table of their numbers.

use super::make::{Cell, Maker};
use super::number;
use super::pack::{Pack, deep, kid, kids, name, parse};
use crate::viewer::page::{Block, Look, Side, What, Words};
use roxmltree::Node;

fn words(text: &str) -> Words {
    let mut words = Words::default();
    words.add(text, Look::default());
    words
}

/// The points of a row or a column, each with its place.
fn points(node: Option<Node>) -> Vec<(usize, String)> {
    let Some(node) = node else { return Vec::new() };
    node.descendants().filter(|n| n.is_element() && name(*n) == "pt").take(5000).filter_map(|n| Some((number_of(n)?, kid(n, "v")?.text()?.to_owned()))).collect()
}

fn number_of(node: Node) -> Option<usize> {
    super::pack::number(node, "idx").filter(|n| *n < 5000)
}

pub fn read(pack: &mut Pack, part: &str) -> Vec<Block> {
    let Ok(Some(text)) = pack.text(part) else { return Vec::new() };
    let Ok(tree) = parse(&text) else { return Vec::new() };
    let Some(chart) = kid(tree.root_element(), "chart") else { return Vec::new() };
    let mut maker = Maker::default();
    let title: String = kid(chart, "title").into_iter().flat_map(|n| n.descendants()).filter(|n| n.is_element() && name(*n) == "t").filter_map(|n| n.text()).collect();
    if !title.trim().is_empty() {
        let mut head = Words::default();
        head.add(title.trim(), Look { strong: true, ..Look::default() });
        maker.put(What::Words(head), 0, None, Side::Begin);
    }
    let rows: Vec<Node> = chart.descendants().filter(|n| n.is_element() && name(*n) == "ser").take(40).collect();
    let names: Vec<String> = rows.iter().map(|s| points(kid(*s, "tx")).pop().map(|p| p.1).unwrap_or_default()).collect();
    // Points of two numbers have one of them where others have a name.
    let first = rows.iter().map(|s| points(kid(*s, "cat").or_else(|| kid(*s, "xVal")))).max_by_key(Vec::len).unwrap_or_default();
    let values: Vec<Vec<(usize, String)>> = rows.iter().map(|s| points(kid(*s, "val").or_else(|| kid(*s, "yVal")))).collect();
    let count = values.iter().chain([&first]).flatten().map(|p| p.0 + 1).max().unwrap_or(0);
    let mut table = vec![vec![String::new(); rows.len() + 1]; count + 1];
    table[0][1..].clone_from_slice(&names);
    for (n, text) in first {
        table[n + 1][0] = text;
    }
    for (column, points) in values.into_iter().enumerate() {
        for (n, text) in points {
            // They are written as the computer keeps them, with sixteen digits.
            table[n + 1][column + 1] = text.parse::<f64>().map_or(text, super::format::plain);
        }
    }
    if count > 0 {
        maker.table(table.into_iter().map(|r| r.into_iter().map(|t| Cell { words: words(&t), ..Default::default() }).collect()).collect(), true, 0);
    }
    maker.page.blocks
}

/// The text of a paragraph of a drawing, whatever its looks.
pub fn plain(node: Node) -> String {
    let mut out = String::new();
    for n in kids(node) {
        match name(n) {
            "r" | "fld" => out += deep(n, &["t"]).and_then(|n| n.text()).unwrap_or_default(),
            "br" => out.push('\n'),
            _ => {}
        }
    }
    out
}

/// The numbers of PowerPoint, as Word names them, and what stands around them.
pub fn numbered(kind: &str, n: u32) -> String {
    let (way, around) = kind.find(['P', 'M']).map_or((kind, ""), |at| kind.split_at(at));
    let way = match way {
        "alphaLc" => "lowerLetter",
        "alphaUc" => "upperLetter",
        "romanLc" => "lowerRoman",
        "romanUc" => "upperRoman",
        w if w.starts_with("arabic1") => "arabicAlpha",
        w if w.starts_with("arabic2") => "arabicAbjad",
        _ => "decimal",
    };
    let n = number::number(n, way);
    match around {
        "ParenBoth" => format!("({n})"),
        "ParenR" => format!("{n})"),
        "Plain" => n,
        "Minus" => format!("{n}-"),
        _ => format!("{n}."),
    }
}
