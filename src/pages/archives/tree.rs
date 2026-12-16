//! The folders of an archive, put together from the paths of its files.

use crate::archives::Listing;
use std::collections::HashMap;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Node {
    pub name: String,
    /// The way to it, with `\` between the folders.
    pub path: String,
    /// The same as it is written in the archive.
    pub raw: String,
    /// Its place in the list of the archive. A folder may not be there itself.
    pub entry: Option<usize>,
    pub dir: bool,
    pub size: u64,
    pub packed: u64,
    pub time: Option<u64>,
    /// How many files are in it.
    pub files: u64,
    pub locked: bool,
}

#[derive(Default)]
pub struct Tree {
    /// What is in each folder. The top is "".
    folders: HashMap<String, Vec<Node>>,
}

impl Tree {
    pub fn of(listing: &Listing) -> Self {
        let mut folders: HashMap<String, Vec<Node>> = HashMap::from([(String::new(), Vec::new())]);
        // Where each folder stands in the one above it.
        let mut places: HashMap<String, (String, usize)> = HashMap::new();
        for (number, entry) in listing.entries.iter().enumerate() {
            let mut above = String::new();
            let mut parts: Vec<(&str, usize)> = Vec::new();
            let mut start = 0;
            for piece in entry.path.split_inclusive(['\\', '/']) {
                let name = piece.trim_end_matches(['\\', '/']);
                if !name.is_empty() && name != "." {
                    parts.push((name, start + name.len()));
                }
                start += piece.len();
            }
            let count = parts.len();
            for (i, (name, end)) in parts.into_iter().enumerate() {
                let last = i + 1 == count;
                let path = if above.is_empty() { name.to_owned() } else { format!("{above}\\{name}") };
                let raw = &entry.path[..end];
                if last && !entry.dir {
                    let node = Node { name: name.into(), path, raw: raw.into(), entry: Some(number), dir: false, size: entry.size.unwrap_or(0), packed: entry.packed.unwrap_or(0), time: entry.time, files: 1, locked: entry.locked };
                    let mut up = above.clone();
                    while let Some((folder, at)) = places.get(&up) {
                        let node = &mut folders.get_mut(folder).expect("it was made before")[*at];
                        (node.size, node.packed, node.files, node.locked) = (node.size + entry.size.unwrap_or(0), node.packed + entry.packed.unwrap_or(0), node.files + 1, node.locked || entry.locked);
                        up = folder.clone();
                    }
                    folders.entry(above).or_default().push(node);
                    break;
                }
                let place = places.entry(path.clone()).or_insert_with(|| {
                    let list = folders.entry(above.clone()).or_default();
                    list.push(Node { name: name.into(), path: path.clone(), raw: raw.into(), dir: true, ..Node::default() });
                    (above.clone(), list.len() - 1)
                });
                if last {
                    let node = &mut folders.get_mut(&place.0).expect("it was made just now")[place.1];
                    (node.entry, node.time) = (Some(number), entry.time);
                }
                folders.entry(path.clone()).or_default();
                above = path;
            }
        }
        Self { folders }
    }

    /// Folders first, and names in the order in which people count.
    pub fn sort(&mut self) {
        for list in self.folders.values_mut() {
            list.sort_by(|a, b| b.dir.cmp(&a.dir).then_with(|| crate::media::library::natural(&a.name, &b.name)));
        }
    }

    pub fn at(&self, folder: &str) -> &[Node] {
        self.folders.get(folder).map_or(&[], |f| f)
    }

    pub fn has(&self, folder: &str) -> bool {
        self.folders.contains_key(folder)
    }

    pub fn node(&self, path: &str) -> Option<&Node> {
        let folder = path.rsplit_once('\\').map_or("", |(f, _)| f);
        self.at(folder).iter().find(|n| n.path == path)
    }

    /// All whose name has these words in it.
    pub fn find(&self, words: &str) -> Vec<&Node> {
        let words = words.to_lowercase();
        self.folders.values().flatten().filter(|n| n.name.to_lowercase().contains(&words)).collect()
    }

    /// The places in the list of this and all below it.
    pub fn entries(&self, node: &Node) -> Vec<usize> {
        let mut all: Vec<usize> = node.entry.into_iter().collect();
        let mut waiting: Vec<&str> = if node.dir { vec![&node.path] } else { Vec::new() };
        while let Some(folder) = waiting.pop() {
            for node in self.at(folder) {
                all.extend(node.entry);
                if node.dir {
                    waiting.push(&node.path);
                }
            }
        }
        all
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::archives::Entry;

    #[test]
    fn folders_come_from_the_paths() {
        let file = |path: &str, size| Entry { path: path.into(), size: Some(size), packed: Some(size / 2), ..Entry::default() };
        let dir = |path: &str| Entry { path: path.into(), dir: true, time: Some(7), ..Entry::default() };
        let listing = Listing { entries: vec![file(r"a\b\1.txt", 10), dir(r"a\b"), file(r".\a\2.txt", 4), file("top.txt", 1), dir("empty"), file(r"a/b/3.txt", 6)], ..Listing::default() };
        let tree = Tree::of(&listing);
        let names = |f: &str| tree.at(f).iter().map(|n| n.name.as_str()).collect::<Vec<_>>();
        assert_eq!((names(""), names("a"), names(r"a\b")), (vec!["a", "top.txt", "empty"], vec!["b", "2.txt"], vec!["1.txt", "3.txt"]));
        let a = tree.node("a").unwrap();
        assert_eq!((a.size, a.packed, a.files, a.entry), (20, 10, 3, None));
        assert_eq!(tree.node(r"a\b").unwrap().time, Some(7));
        assert_eq!(tree.node(r"a\2.txt").unwrap().raw, r".\a\2.txt");
        let mut all = tree.entries(a);
        all.sort_unstable();
        assert_eq!(all, [0, 1, 2, 5]);
        assert!(tree.has("empty") && !tree.has("top.txt"));
        assert_eq!(tree.find("TXT").len(), 4);
        let mut tree = tree;
        tree.sort();
        assert_eq!(tree.at("").iter().map(|n| n.name.as_str()).collect::<Vec<_>>(), ["a", "empty", "top.txt"]);
    }
}
