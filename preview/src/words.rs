//! What the library in Windows' File Explorer and our program say to each other, through two pipes. Both have this file.
//! Each message is one letter, the length of what follows, and that.

use std::io::{Read, Result, Write};

/// Starts our program for this.
#[allow(dead_code)]
pub const WORD: &str = "--view-pane";

/// A file is larger than what is copied for a look at it.
#[allow(dead_code)]
pub const MOST_BYTES: u64 = 1 << 30;
/// The longest side of what is shown.
#[allow(dead_code)]
pub const MOST_SIDE: u32 = 8192;

/// From Explorer to our program. Numbers are `i32`, the lower byte first.
#[allow(dead_code)]
pub mod to {
    /// A file: a number for it, and its name.
    pub const FILE: u8 = b'F';
    /// What is in it, part by part.
    pub const BYTES: u8 = b'B';
    /// That was all. One of the numbers in `end`.
    pub const END: u8 = b'E';
    /// It is not looked at any more.
    pub const CLOSE: u8 = b'X';
    /// The width and height of the place, and the points of an inch.
    pub const SIZE: u8 = b'S';
    /// The colour behind it: red, green and blue.
    pub const GROUND: u8 = b'G';
    /// Where the pointer is, and the keys that are held.
    pub const MOVE: u8 = b'M';
    /// The same, then the button (0, 1, 2) and whether it is down.
    pub const BUTTON: u8 = b'D';
    pub const LEAVE: u8 = b'L';
    /// How far it was turned sideways and up, in 120ths of a step, and the keys that are held.
    pub const WHEEL: u8 = b'W';
    /// Its number in Windows, whether it is down, whether it repeats, and the keys that are held.
    pub const KEY: u8 = b'K';
    pub const LETTER: u8 = b'T';
    pub const FOCUS: u8 = b'O';
    /// The last picture was painted, so there may be another one.
    pub const PAINTED: u8 = b'P';
}

/// How a file ended.
#[allow(dead_code)]
pub mod end {
    pub const WHOLE: i32 = 0;
    pub const TOO_LARGE: i32 = 1;
    pub const UNREADABLE: i32 = 2;
}

/// The keys that are held.
#[allow(dead_code)]
pub mod held {
    pub const SHIFT: i32 = 1;
    pub const CTRL: i32 = 2;
    pub const ALT: i32 = 4;
}

/// From our program to Explorer.
#[allow(dead_code)]
pub mod from {
    /// The number of the file, a width and a height, and the points: blue, green, red and one more.
    pub const PICTURE: u8 = b'p';
    /// How the pointer looks, as the number of one that Windows has.
    pub const POINTER: u8 = b'c';
    /// A text for the clipboard.
    pub const COPY: u8 = b'y';
    /// Whether something is typed into a field, so that all keys are letters.
    pub const TYPING: u8 = b't';
}

/// One message as it goes through the pipe.
#[allow(dead_code)]
pub fn message(kind: u8, numbers: &[i32], rest: &[u8]) -> Vec<u8> {
    let long = numbers.len() * 4 + rest.len();
    let mut out = Vec::with_capacity(5 + long);
    out.push(kind);
    out.extend((long as u32).to_le_bytes());
    numbers.iter().for_each(|n| out.extend(n.to_le_bytes()));
    out.extend(rest);
    out
}

/// The next one, and an error for one that is longer than `most`.
#[allow(dead_code)]
pub fn next(from: &mut impl Read, most: usize) -> Result<(u8, Vec<u8>)> {
    let mut head = [0; 5];
    from.read_exact(&mut head)?;
    let long = u32::from_le_bytes([head[1], head[2], head[3], head[4]]) as usize;
    if long > most {
        return Err(std::io::ErrorKind::InvalidData.into());
    }
    let mut body = vec![0; long];
    from.read_exact(&mut body)?;
    Ok((head[0], body))
}

#[allow(dead_code)]
pub fn send(to: &mut impl Write, message: &[u8]) -> Result<()> {
    to.write_all(message)?;
    to.flush()
}

/// The first `N` numbers of a message, and what comes after them.
#[allow(dead_code)]
pub fn numbers<const N: usize>(body: &[u8]) -> Option<([i32; N], &[u8])> {
    let (head, rest) = body.split_at_checked(N * 4)?;
    let mut all = [0; N];
    for (n, four) in all.iter_mut().zip(head.chunks_exact(4)) {
        *n = i32::from_le_bytes([four[0], four[1], four[2], four[3]]);
    }
    Some((all, rest))
}
