//! Databases that Windows' own SQLite writes here, and what is read from them.

use super::*;
use crate::scratch::Scratch;
use crate::viewer::reader::{Answer, How, Reader, Want, Wish};
use std::ffi::{CString, c_char, c_int, c_void};
use std::path::Path;
use std::ptr::{null, null_mut};

#[link(name = "winsqlite3", kind = "raw-dylib")]
unsafe extern "system" {
    fn sqlite3_open(name: *const c_char, out: *mut *mut c_void) -> c_int;
    fn sqlite3_exec(base: *mut c_void, sql: *const c_char, each: *const c_void, what: *const c_void, why: *mut *mut c_char) -> c_int;
    fn sqlite3_close(base: *mut c_void) -> c_int;
    fn sqlite3_errmsg(base: *mut c_void) -> *const c_char;
}

struct Made(*mut c_void);

impl Made {
    fn new(file: &Path) -> Self {
        let mut base = null_mut();
        assert_eq!(unsafe { sqlite3_open(CString::new(file.to_str().unwrap()).unwrap().as_ptr(), &mut base) }, 0);
        Self(base)
    }

    fn run(&self, sql: &str) {
        let done = unsafe { sqlite3_exec(self.0, CString::new(sql).unwrap().as_ptr(), null(), null(), null_mut()) };
        assert_eq!(done, 0, "{sql}: {:?}", unsafe { std::ffi::CStr::from_ptr(sqlite3_errmsg(self.0)) });
    }
}

impl Drop for Made {
    fn drop(&mut self) {
        unsafe { sqlite3_close(self.0) };
    }
}

fn folder(name: &str) -> Scratch {
    Scratch::new(&format!("viewer base {name}"))
}

fn made(file: &Path, sql: &str) -> Vec<u8> {
    Made::new(file).run(sql);
    std::fs::read(file).unwrap()
}

fn read(bytes: &[u8], sheet: Option<u32>) -> (Table, About) {
    open(Store::Bytes(bytes.to_vec()), None, sheet).unwrap()
}

fn all(table: &mut Table) -> Vec<Vec<String>> {
    table.rows(0, 100_000).unwrap().into_iter().map(|r| r.1).collect()
}

pub fn sample(file: &Path) {
    let _ = std::fs::remove_file(file);
    let mut sql = "CREATE TABLE cities (id INTEGER PRIMARY KEY, name TEXT NOT NULL, country TEXT, people INTEGER, area REAL); CREATE TABLE rivers (name TEXT, long_km REAL); CREATE TABLE notes (id INTEGER PRIMARY KEY, written TEXT, text TEXT); CREATE VIEW large AS SELECT * FROM cities WHERE people > 3000000; INSERT INTO rivers VALUES ('Karun', 950), ('Elbe', 1094);".to_owned();
    for n in 0..300 {
        let (name, country, people, area) = [("Tehran", "Iran", 9_000_000, 730.0), ("Berlin", "Germany", 3_700_000, 891.7), ("Lisbon", "Portugal", 545_000, 100.05), ("Kyoto", "Japan", 1_460_000, 827.8), ("تبریز", "Iran", 1_560_000, 324.0)][n % 5];
        sql += &format!("INSERT INTO cities (name, country, people, area) VALUES ('{name}', '{country}', {}, {area});", people + n);
    }
    Made::new(file).run(&sql);
}

const MANY: &str = "
    CREATE TABLE \"Cities, all\" (id INTEGER PRIMARY KEY, name TEXT NOT NULL DEFAULT 'x', [size of it] REAL, /* a, b */ code VARCHAR(10, 2), picture BLOB, CHECK (id > 0)); -- so
    INSERT INTO \"Cities, all\" VALUES (3, 'تهران', 9, 'a', x'89504E470D0A1A0A00'), (-(-7), 'Bern', 1.5e300, NULL, NULL), (900000000000, 'Oslo', -0.25, 'it''s', x'');
    ALTER TABLE \"Cities, all\" ADD COLUMN later TEXT DEFAULT 'new';
    ALTER TABLE \"Cities, all\" ADD COLUMN count INT DEFAULT -5;
    INSERT INTO \"Cities, all\" (id, name, later, count) VALUES (900000000001, 'Rome', NULL, 1);
    CREATE TABLE bare (word TEXT, n INT, extra, PRIMARY KEY (n, word)) WITHOUT ROWID;
    INSERT INTO bare VALUES ('b', 2, 'x'), ('a', 2, 'y'), ('c', 1, 'z');
    CREATE TABLE worked (a INT, twice INT AS (a * 2), b INT GENERATED ALWAYS AS (a + 1) STORED, last);
    INSERT INTO worked (a, last) VALUES (5, 'end');
    CREATE TABLE key_down (id INTEGER PRIMARY KEY DESC, t);
    INSERT INTO key_down VALUES (8, 'own');
    CREATE TABLE none_here (a, b);
    CREATE VIEW seen AS SELECT 1;
    CREATE INDEX quick ON bare (word);";

#[test]
fn tables_and_their_rows_are_read() {
    let folder = folder("all");
    for (n, code) in ["", "PRAGMA encoding = 'UTF-16le'; PRAGMA page_size = 512;", "PRAGMA encoding = 'UTF-16be'; PRAGMA page_size = 65536;"].into_iter().enumerate() {
        let bytes = made(&folder.join(format!("{n}.db")), &format!("{code}{MANY}"));
        let (mut table, about) = read(&bytes, None);
        assert_eq!(about.sheets, ["bare", "Cities, all", "key_down", "none_here", "worked"]);
        assert_eq!((about.sheet, about.hidden), (0, 1));
        assert_eq!(table.head.clone().unwrap(), ["word", "n", "extra"]);
        assert_eq!(all(&mut table), [["c", "1", "z"], ["a", "2", "y"], ["b", "2", "x"]]);
        let (mut table, _) = read(&bytes, Some(1));
        assert_eq!(table.head.clone().unwrap(), ["id", "name", "size of it", "code", "picture", "later", "count"]);
        assert_eq!(all(&mut table), [
            ["3", "تهران", "9.0", "a", "[PNG, 9 B]", "new", "-5"],
            ["7", "Bern", "1.5e300", "", "", "new", "-5"],
            ["900000000000", "Oslo", "-0.25", "it's", "[0 B]", "new", "-5"],
            ["900000000001", "Rome", "", "", "", "", "1"],
        ]);
        assert_eq!(all(&mut read(&bytes, Some(2)).0), [["8", "own"]]);
        assert!(all(&mut read(&bytes, Some(3)).0).is_empty());
        let (mut table, _) = read(&bytes, Some(4));
        assert_eq!((table.head.clone().unwrap(), all(&mut table)), (vec!["a".to_owned(), "b".into(), "last".into()], vec![vec!["5".to_owned(), "6".into(), "end".into()]]));
    }
}

#[test]
fn many_and_long_rows_are_read_sorted_and_found() {
    let folder = folder("many");
    let sql = "PRAGMA page_size = 1024;
        CREATE TABLE t (n INTEGER PRIMARY KEY, back INT, words TEXT, big BLOB, after TEXT);
        WITH RECURSIVE c (n) AS (SELECT 1 UNION ALL SELECT n + 1 FROM c WHERE n < 60000) INSERT INTO t SELECT n, 60000 - n, 'word ' || n, CASE WHEN n % 1000 = 0 THEN zeroblob(300000) END, 'end' || n FROM c;
        CREATE TABLE w (k TEXT PRIMARY KEY, v INT, long TEXT) WITHOUT ROWID;
        WITH RECURSIVE c (n) AS (SELECT 0 UNION ALL SELECT n + 1 FROM c WHERE n < 19999) INSERT INTO w SELECT printf('%06d', n), n * 3, CASE n % 100 WHEN 0 THEN printf('%.*c', 5000, 'y') ELSE 'z' END FROM c;
        DELETE FROM t WHERE n BETWEEN 20001 AND 30000;";
    let file = folder.join("many.sqlite");
    let bytes = made(&file, sql);
    let (mut table, _) = read(&bytes, Some(0));
    assert!(!table.known().done, "not all is read at once");
    let one = |t: &mut Table, n: u32| t.rows(n, 1).unwrap().remove(0);
    assert_eq!(one(&mut table, 999), (999, ["1000", "59000", "word 1000", "[293 KB]", "end1000"].map(String::from).to_vec()));
    assert_eq!(one(&mut table, 20_000).1[..2], ["30001", "29999"]);
    let rows = all(&mut table);
    let wanted: Vec<u32> = (1..=20_000).chain(30_001..=60_000).collect();
    assert_eq!((rows.len(), table.known().done, table.known().rows), (50_000, true, 50_000));
    assert!(rows.iter().zip(&wanted).all(|(r, n)| r[0] == n.to_string() && r[1] == (60_000 - n).to_string() && r[4] == format!("end{n}")));
    let (hits, next) = table.find(&crate::viewer::fold::asked("END59999"), 0, 9, Duration::from_secs(20)).unwrap();
    assert_eq!((hits, next), (vec![(49_998, 4, 5)], 50_000));
    table.sort(Some((1, false))).unwrap();
    assert_eq!(one(&mut table, 0), (49_999, ["60000", "0", "word 60000", "[293 KB]", "end60000"].map(String::from).to_vec()));

    // Rows also lie between the pages of this one.
    let (mut table, _) = read(&bytes, Some(1));
    let rows = all(&mut table);
    assert_eq!(rows.len(), 20_000);
    assert!(rows.iter().enumerate().all(|(n, r)| r[0] == format!("{n:06}") && r[1] == (n * 3).to_string() && r[2].chars().count() == if n % 100 == 0 { 2001 } else { 1 }));

    // The way the window gets them.
    let (mut reader, facts) = Reader::open(Store::of(std::fs::File::open(&file).unwrap()).unwrap(), "many.sqlite", &Wish { sheet: Some(1), ..Default::default() }).unwrap();
    assert_eq!((facts.how, facts.head.unwrap().len()), (How::Grid, 3));
    let Answer::Cells(rows) = reader.answer(Want::Cells { from: 19_999, count: 5 }).unwrap() else { panic!() };
    assert_eq!(rows, [(19_999, vec!["019999".to_owned(), "59997".into(), "z".into()])]);
}

/// While a program has it open, the newest rows are only in the second file.
#[test]
fn rows_that_are_not_in_their_place_yet_are_read_too() {
    let folder = folder("open");
    let file = folder.join("open.db");
    let near = folder.join("open.db-wal");
    let base = Made::new(&file);
    base.run("PRAGMA journal_mode = WAL; CREATE TABLE t (a); INSERT INTO t VALUES ('one');");
    base.run("PRAGMA wal_checkpoint(TRUNCATE); INSERT INTO t VALUES ('two');");
    let (bytes, new) = (std::fs::read(&file).unwrap(), std::fs::read(&near).unwrap());
    base.run("INSERT INTO t VALUES ('three')");
    let newest = std::fs::read(&near).unwrap();
    let rows = |new: &[u8]| all(&mut open(Store::Bytes(bytes.clone()), Some(Store::Bytes(new.to_vec())), None).unwrap().0).concat();
    assert_eq!((all(&mut read(&bytes, None).0).concat(), rows(&new), rows(&newest)), (vec!["one".to_owned()], vec!["one".to_owned(), "two".into()], vec!["one".to_owned(), "two".into(), "three".into()]));
    assert_eq!(rows(&newest[..newest.len() - 9]), ["one", "two"], "what was not written to its end does not count");
    let mut broken = newest.clone();
    broken[2000] ^= 1;
    assert_eq!(rows(&broken), ["one"]);
    // Through the process that reads, while the other still has it open.
    let mut one = crate::viewer::worker::worker(false).unwrap();
    let facts = one.writing(&file, &Wish::default()).unwrap();
    assert_eq!(facts.office.unwrap().sheets, ["t"]);
    let Answer::Cells(rows) = one.answer(&Want::Cells { from: 0, count: 9 }).unwrap() else { panic!() };
    assert_eq!(rows.len(), 3);
    drop(base);
}

#[test]
fn how_a_table_was_made_is_understood() {
    let names = |sql: &str| shape(sql).columns.iter().map(|c| format!("{}{}{}", c.name, if c.is_row { "*" } else { "" }, if c.usual.is_empty() { String::new() } else { format!("={}", c.usual) })).collect::<Vec<_>>().join(" ");
    for (sql, told) in [
        ("CREATE TABLE a(b,c)", "b c"),
        ("CREATE TABLE \"a(\"\"b\"(\"c d\" INTEGER PRIMARY KEY AUTOINCREMENT, `e` text default 'it''s, so')", "c d* e=it's, so"),
        ("CREATE TABLE a(x INTEGER, y INT DEFAULT (1+2), z DEFAULT +4, PRIMARY KEY(x ASC))", "x* y z=4"),
        ("CREATE TABLE a(x INT PRIMARY KEY, foreign_id INTEGER REFERENCES b(c, d) ON DELETE SET NULL)", "x foreign_id"),
        ("CREATE TABLE a(x INTEGER, y INTEGER, CONSTRAINT p PRIMARY KEY(x, y))", "x y"),
        ("CREATE TABLE a(نام TEXT, \"check\" INT)", "نام check"),
        ("CREATE TABLE a", ""), ("", ""), ("(((", ""), ("CREATE TABLE a('", ""),
    ] {
        assert_eq!(names(sql), told, "{sql}");
    }
}

/// Whatever is broken, nothing falls over and nothing goes on without end.
#[test]
fn damaged_ones_do_no_harm() {
    let folder = folder("broken");
    let mut bytes = made(&folder.join("a.db"), &format!("PRAGMA page_size = 512;{MANY} WITH RECURSIVE c (n) AS (SELECT 1 UNION ALL SELECT n + 1 FROM c WHERE n < 60) INSERT INTO worked (a, last) SELECT n, printf('%.*c', n * 17, 'q') FROM c;"));
    let look = |bytes: &[u8]| {
        let since = std::time::Instant::now();
        for sheet in [None, Some(1), Some(4)] {
            if let Ok((mut table, _)) = open(Store::Bytes(bytes.to_vec()), None, sheet) {
                let _ = table.rows(0, 400);
            }
        }
        assert!(since.elapsed() < Duration::from_secs(3), "it takes {:?}", since.elapsed());
    };
    let count = bytes.len();
    // All that says where something is, at the start of each page, and some of the rest.
    for n in (0..count).filter(|n| *n < 700 || n % 512 < 24 || n % 7 == 0) {
        let was = bytes[n];
        for bits in [0xFF, 0x05] {
            bytes[n] = was ^ bits;
            look(&bytes);
        }
        bytes[n] = was;
    }
    for n in (0..count).step_by(211) {
        look(&bytes[..n]);
    }
    assert!(matches!(open(Store::Bytes(made(&folder.join("b.db"), "CREATE VIEW a AS SELECT 1")), None, None), Err(Trouble::Empty)));
}
