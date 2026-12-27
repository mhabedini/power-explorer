//! How Excel writes a number: `#,##0.00`, `0%`, `yyyy-mm-dd` and all the others.

/// One way to write numbers, ready to be used.
#[derive(Clone, Debug, Default)]
pub struct Format {
    sections: Vec<Section>,
}

#[derive(Clone, Debug, Default)]
struct Section {
    only: Option<(Than, f64)>,
    signs: Vec<Sign>,
    /// As in Iran.
    persian: bool,
    digits: Option<char>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Than {
    Less,
    LessOrSame,
    More,
    MoreOrSame,
    Same,
    Other,
}

#[derive(Clone, Debug, PartialEq)]
enum Sign {
    Text(String),
    /// `0`, `#` or `?`, or a digit that belongs below a stroke.
    Digit(char),
    Point,
    Comma,
    Percent,
    /// With a plus before it.
    Power(bool),
    Stroke,
    General,
    Words,
    Year(usize),
    Month(usize),
    Day(usize),
    Hour(usize),
    Minute(usize),
    Second(usize),
    /// Of a second.
    Part(usize),
    /// Before or after noon, in one letter or two.
    Half(bool),
    /// All hours, minutes or seconds together.
    All(char, usize),
}

impl Sign {
    fn is_of_time(&self) -> bool {
        matches!(self, Self::Year(_) | Self::Month(_) | Self::Day(_) | Self::Hour(_) | Self::Minute(_) | Self::Second(_) | Self::Half(_) | Self::All(..))
    }
}

/// With as many digits as a computer is sure of, and no more.
pub fn plain(value: f64) -> String {
    if value == 0.0 {
        return "0".into();
    }
    if !value.is_finite() {
        return value.to_string();
    }
    if !(1e-9..1e15).contains(&value.abs()) {
        let text = format!("{value:.14E}");
        let (front, power) = text.split_once('E').unwrap_or((&text, "0"));
        let front = if front.contains('.') { front.trim_end_matches('0').trim_end_matches('.') } else { front };
        return format!("{front}E{}{power}", if power.starts_with('-') { "" } else { "+" });
    }
    let places = (14 - value.abs().log10().floor() as i32).clamp(0, 24) as usize;
    let text = format!("{value:.places$}");
    if text.contains('.') { text.trim_end_matches('0').trim_end_matches('.').to_owned() } else { text }
}

/// The digits before and after the point. A half is rounded up, as people do it.
fn rounded(value: f64, places: usize) -> (String, String) {
    let text = format!("{:.14e}", value.abs());
    let (front, power) = text.split_once('e').unwrap_or((&text, "0"));
    let power: i32 = power.parse().unwrap_or(0);
    let mut digits: Vec<u8> = front.bytes().filter(u8::is_ascii_digit).map(|b| b - b'0').collect();
    // How many of them stand before the point.
    let mut before = power + 1;
    if before < 1 {
        digits.splice(0..0, std::iter::repeat_n(0, (1 - before) as usize));
        before = 1;
    }
    let keep = before as usize + places;
    if digits.len() > keep {
        let up = digits[keep] >= 5;
        digits.truncate(keep);
        if up {
            let mut at = keep;
            loop {
                if at == 0 {
                    digits.insert(0, 1);
                    before += 1;
                    break;
                }
                at -= 1;
                if digits[at] < 9 {
                    digits[at] += 1;
                    break;
                }
                digits[at] = 0;
            }
        }
    }
    digits.resize(before as usize + places, 0);
    let text = |d: &[u8]| d.iter().map(|d| char::from(b'0' + d)).collect::<String>();
    let whole = text(&digits[..before as usize]);
    (whole.trim_start_matches('0').to_owned(), text(&digits[before as usize..]))
}

impl Section {
    fn new(code: &[char]) -> Self {
        let mut out = Self::default();
        let mut at = 0;
        let small: Vec<char> = code.iter().map(char::to_ascii_lowercase).collect();
        let starts = |at: usize, with: &str| with.chars().enumerate().all(|(n, c)| small.get(at + n) == Some(&c));
        while at < code.len() {
            let c = small[at];
            let same = small[at..].iter().take_while(|o| **o == c).count();
            match c {
                '"' => {
                    let long = code[at + 1..].iter().position(|c| *c == '"').unwrap_or(code.len() - at - 1);
                    out.signs.push(Sign::Text(code[at + 1..at + 1 + long].iter().collect()));
                    at += long + 2;
                }
                '\\' | '!' => {
                    out.signs.extend(code.get(at + 1).map(|c| Sign::Text(c.to_string())));
                    at += 2;
                }
                // As wide as another sign.
                '_' => {
                    out.signs.push(Sign::Text(" ".into()));
                    at += 2;
                }
                // Fills the cell with it.
                '*' => at += 2,
                '[' => {
                    let long = code[at + 1..].iter().position(|c| *c == ']').unwrap_or(code.len() - at - 1);
                    out.bracket(&code[at + 1..at + 1 + long].iter().collect::<String>());
                    at += long + 2;
                }
                _ if starts(at, "general") => {
                    out.signs.push(Sign::General);
                    at += 7;
                }
                _ if starts(at, "am/pm") => {
                    out.signs.push(Sign::Half(false));
                    at += 5;
                }
                _ if starts(at, "a/p") => {
                    out.signs.push(Sign::Half(true));
                    at += 3;
                }
                'e' if matches!(small.get(at + 1), Some('+' | '-')) => {
                    out.signs.push(Sign::Power(small[at + 1] == '+'));
                    at += 2;
                }
                'y' | 'e' | 'm' | 'd' | 'h' | 's' => {
                    out.signs.push(match c {
                        'y' | 'e' => Sign::Year(if c == 'e' { 4 } else { same }),
                        'm' => Sign::Month(same),
                        'd' => Sign::Day(same),
                        'h' => Sign::Hour(same),
                        _ => Sign::Second(same),
                    });
                    at += same;
                }
                '.' if matches!(out.signs.last(), Some(Sign::Second(_) | Sign::All('s', _))) && small.get(at + 1) == Some(&'0') => {
                    let same = small[at + 1..].iter().take_while(|c| **c == '0').count();
                    out.signs.push(Sign::Part(same.min(3)));
                    at += 1 + same;
                }
                _ => {
                    out.signs.push(match c {
                        '0' | '#' | '?' => Sign::Digit(c),
                        '1'..='9' if out.signs.contains(&Sign::Stroke) => Sign::Digit(c),
                        '.' => Sign::Point,
                        ',' => Sign::Comma,
                        '%' => Sign::Percent,
                        '/' => Sign::Stroke,
                        '@' => Sign::Words,
                        _ => Sign::Text(code[at].to_string()),
                    });
                    at += 1;
                }
            }
        }
        // The same letter stands for months and minutes. What is beside it says which.
        let times: Vec<usize> = (0..out.signs.len()).filter(|n| out.signs[*n].is_of_time()).collect();
        for (n, at) in times.iter().enumerate() {
            let near = |n: Option<usize>| n.and_then(|n| times.get(n)).map(|n| &out.signs[*n]);
            if let Sign::Month(long @ 1..=2) = out.signs[*at]
                && (matches!(near(n.checked_sub(1)), Some(Sign::Hour(_) | Sign::All('h', _))) || matches!(near(Some(n + 1)), Some(Sign::Second(_) | Sign::All('s', _))))
            {
                out.signs[*at] = Sign::Minute(long);
            }
        }
        out
    }

    fn bracket(&mut self, text: &str) {
        const PERSIAN: u32 = 22;
        let small = text.to_ascii_lowercase();
        let first = small.chars().next().unwrap_or(' ');
        if matches!(first, 'h' | 'm' | 's') && small.chars().all(|c| c == first) {
            return self.signs.push(Sign::All(first, small.len()));
        }
        if let Some(rest) = text.strip_prefix('$') {
            let (sign, place) = rest.split_once('-').unwrap_or((rest, ""));
            if !sign.is_empty() {
                self.signs.push(Sign::Text(sign.into()));
            }
            // As a number: the shape of the digits, the calendar, and the language. Newer files have the name of the language.
            let (shape, calendar) = match place.split_once(',') {
                Some((_, calendar)) => (0, u32::from_str_radix(calendar, 16).unwrap_or(0)),
                None => u32::from_str_radix(place, 16).map_or((0, 0), |n| (n >> 24, n >> 16 & 0xFF)),
            };
            self.persian |= calendar & 0xFF == PERSIAN;
            self.digits = match shape { 2 => Some('٠'), 3 => Some('۰'), _ => self.digits };
            return;
        }
        let than = [("<=", Than::LessOrSame), (">=", Than::MoreOrSame), ("<>", Than::Other), ("<", Than::Less), (">", Than::More), ("=", Than::Same)];
        if let Some((than, value)) = than.iter().find_map(|(sign, than)| Some((*than, text.strip_prefix(sign)?.trim().parse().ok()?))) {
            self.only = Some((than, value));
        }
    }

    fn fits(&self, value: f64) -> Option<bool> {
        let (than, other) = self.only?;
        Some(match than {
            Than::Less => value < other,
            Than::LessOrSame => value <= other,
            Than::More => value > other,
            Than::MoreOrSame => value >= other,
            Than::Same => value == other,
            Than::Other => value != other,
        })
    }

    fn write(&self, value: f64, late: bool) -> String {
        let out = if self.signs.iter().any(Sign::is_of_time) { time(self, value, late) } else { self.count(value) };
        match self.digits {
            Some(zero) => out.chars().map(|c| c.to_digit(10).and_then(|d| char::from_u32(zero as u32 + d)).unwrap_or(c)).collect(),
            None => out,
        }
    }

    fn count(&self, value: f64) -> String {
        let signs = &self.signs;
        let is_digit = |s: &Sign| matches!(s, Sign::Digit(_));
        let Some(last) = signs.iter().rposition(is_digit) else {
            return signs.iter().map(|s| match s {
                Sign::Text(t) => t.clone(),
                Sign::General | Sign::Words => plain(value),
                Sign::Percent => "%".into(),
                Sign::Stroke => "/".into(),
                Sign::Point => ".".into(),
                Sign::Comma => ",".into(),
                _ => String::new(),
            }).collect();
        };
        let mut value = value * 100f64.powi(signs.iter().filter(|s| **s == Sign::Percent).count() as i32);
        if let Some(stroke) = signs.iter().position(|s| *s == Sign::Stroke).filter(|n| signs[..*n].iter().any(is_digit) && *n < last) {
            return self.fraction(value, stroke);
        }
        let power = signs.iter().position(|s| matches!(s, Sign::Power(_)));
        let body = power.unwrap_or(signs.len());
        let point = signs[..body].iter().position(|s| *s == Sign::Point).unwrap_or(body);
        let whole: Vec<usize> = (0..point).filter(|n| is_digit(&signs[*n])).collect();
        let places: Vec<usize> = (point..body).filter(|n| is_digit(&signs[*n])).collect();
        // A comma after all digits divides by a thousand, and one among them parts the thousands.
        let end = whole.last().map_or(0, |n| n + 1);
        let scale = signs[end..].iter().take_while(|s| **s == Sign::Comma).count();
        let after = places.last().map_or(0, |n| signs[n + 1..].iter().take_while(|s| **s == Sign::Comma).count());
        value /= 1000f64.powi((scale + after) as i32);
        let parted = whole.first().is_some_and(|first| signs[*first..end].contains(&Sign::Comma));
        let mut times = 0i32;
        if power.is_some() && value != 0.0 {
            let step = whole.len().max(1) as i32;
            times = (value.abs().log10().floor() as i32).div_euclid(step) * step;
            if rounded(value / 10f64.powi(times), places.len()).0.len() > step as usize {
                times += step;
            }
            value /= 10f64.powi(times);
        }
        let (front, back) = rounded(value, places.len());
        let mut front: Vec<char> = front.chars().collect();
        let shown = back.trim_end_matches('0').len();
        let mut out = String::new();
        for (n, sign) in signs.iter().enumerate() {
            match sign {
                Sign::Text(t) => out += t,
                Sign::Percent => out.push('%'),
                Sign::General | Sign::Words => out += &plain(value),
                Sign::Point if n == point => out.push('.'),
                Sign::Point => out.push('.'),
                Sign::Stroke => out.push('/'),
                Sign::Digit(kind) if n < point => {
                    let left = whole.iter().filter(|w| **w >= n).count();
                    // The first place takes all digits that have none of their own.
                    let take = if whole[0] == n { front.len().saturating_sub(left - 1) } else { usize::from(front.len() >= left) };
                    let push = |out: &mut String, c: char, from_end: usize| {
                        out.push(c);
                        if parted && from_end > 1 && (from_end - 1) % 3 == 0 {
                            out.push(',');
                        }
                    };
                    if take == 0 {
                        match kind { '0' => push(&mut out, '0', left), '?' => out.push('\u{2007}'), _ => {} }
                    }
                    for _ in 0..take {
                        let from_end = front.len();
                        let c = front.remove(0);
                        push(&mut out, c, from_end);
                    }
                }
                Sign::Digit(kind) if n < body => {
                    let at = places.iter().position(|p| *p == n).unwrap_or(0);
                    match kind {
                        '#' if at >= shown => {}
                        '?' if at >= shown => out.push('\u{2007}'),
                        _ => out.push_str(&back[at..=at]),
                    }
                }
                Sign::Power(plus) => {
                    let long = signs[n..].iter().filter(|s| is_digit(s)).count();
                    out += if times < 0 { "E-" } else if *plus { "E+" } else { "E" };
                    out += &format!("{:0long$}", times.abs());
                }
                _ => {}
            }
        }
        out
    }

    /// Such as 1 3/4.
    fn fraction(&self, value: f64, stroke: usize) -> String {
        let signs = &self.signs;
        let is_digit = |s: &Sign| matches!(s, Sign::Digit(_));
        // The digits right before the stroke, and whether there are more before these.
        let above = signs[..stroke].iter().rposition(is_digit).unwrap_or(0);
        let above = (0..=above).rev().take_while(|n| is_digit(&signs[*n])).last().unwrap_or(0);
        let has_whole = signs[..above].iter().any(is_digit);
        let below: String = signs[stroke + 1..].iter().skip_while(|s| !is_digit(s)).map_while(|s| if let Sign::Digit(c) = s { Some(*c) } else { None }).collect();
        let whole = if has_whole { value.trunc() } else { 0.0 };
        let rest = value - whole;
        let fixed = below.parse::<u32>().ok().filter(|n| *n > 0);
        let of = |n: u32| ((rest * f64::from(n)).round(), n);
        let (mut top, bottom) = match fixed {
            Some(n) => of(n),
            None => (1..10u32.pow(below.len().clamp(1, 3) as u32)).map(of).fold((rest.round(), 1), |best, one| {
                let far = |(a, b): (f64, u32)| (a / f64::from(b) - rest).abs();
                if far(one) + 1e-9 < far(best) { one } else { best }
            }),
        };
        let mut whole = whole;
        if has_whole && top >= f64::from(bottom) {
            (whole, top) = (whole + 1.0, 0.0);
        }
        match () {
            _ if has_whole && top == 0.0 => plain(whole),
            _ if has_whole && whole != 0.0 => format!("{} {top}/{bottom}", plain(whole)),
            _ => format!("{top}/{bottom}"),
        }
    }
}

/// Days since the first of January 1970, as a year, a month and a day.
fn date(days: i64) -> (i64, i64, i64) {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let of_era = z.rem_euclid(146_097);
    let year = (of_era - of_era / 1460 + of_era / 36_524 - of_era / 146_096) / 365;
    let of_year = of_era - (365 * year + year / 4 - year / 100);
    let month = (5 * of_year + 2) / 153;
    let day = of_year - (153 * month + 2) / 5 + 1;
    let month = if month < 10 { month + 3 } else { month - 9 };
    (year + era * 400 + i64::from(month <= 2), month, day)
}

/// The same day in the calendar of Iran.
fn persian((year, month, day): (i64, i64, i64)) -> (i64, i64, i64) {
    const BEFORE: [i64; 12] = [0, 31, 59, 90, 120, 151, 181, 212, 243, 273, 304, 334];
    let leap = if month > 2 { year + 1 } else { year };
    let mut days = 355_666 + 365 * year + (leap + 3) / 4 - (leap + 99) / 100 + (leap + 399) / 400 + day + BEFORE[(month - 1).clamp(0, 11) as usize];
    let mut out = -1595 + 33 * (days / 12_053);
    days %= 12_053;
    out += 4 * (days / 1461);
    days %= 1461;
    if days > 365 {
        out += (days - 1) / 365;
        days = (days - 1) % 365;
    }
    if days < 186 { (out, 1 + days / 31, 1 + days % 31) } else { (out, 7 + (days - 186) / 30, 1 + (days - 186) % 30) }
}

fn time(section: &Section, value: f64, late: bool) -> String {
    const MONTHS: [&str; 12] = ["January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November", "December"];
    const PERSIAN: [&str; 12] = ["فروردین", "اردیبهشت", "خرداد", "تیر", "مرداد", "شهریور", "مهر", "آبان", "آذر", "دی", "بهمن", "اسفند"];
    const DAYS: [&str; 7] = ["Sunday", "Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday"];
    const PERSIAN_DAYS: [&str; 7] = ["یکشنبه", "دوشنبه", "سه‌شنبه", "چهارشنبه", "پنجشنبه", "جمعه", "شنبه"];
    // Neither before the first day nor after the year 9999.
    if !(0.0..2_958_466.0).contains(&value) {
        return plain(value);
    }
    let part = section.signs.iter().find_map(|s| if let Sign::Part(n) = s { Some(*n) } else { None }).unwrap_or(0);
    let fine = 10i64.pow(part as u32);
    let all = (value * 86_400.0 * fine as f64).round() as i64;
    let (seconds, rest) = (all / fine, all % fine);
    let mut days = seconds / 86_400;
    let of_day = seconds % 86_400;
    let weekday = if late { days + 5 } else { days + 6 }.rem_euclid(7) as usize;
    if late {
        days += 1462;
    } else if days < 60 {
        // Excel believes that the year 1900 had a 29th of February.
        days += 1;
    }
    let (year, month, day) = date(days - 25_569);
    let (year, month, day) = if section.persian { persian((year, month, day)) } else { (year, month, day) };
    let (months, names) = if section.persian { (PERSIAN, PERSIAN_DAYS) } else { (MONTHS, DAYS) };
    let half = section.signs.iter().any(|s| matches!(s, Sign::Half(_)));
    let hour = of_day / 3600;
    let two = |n: i64, long: usize| if long >= 2 { format!("{n:02}") } else { n.to_string() };
    let name = |all: &[&str], n: usize, long: usize| match all.get(n) {
        Some(name) if long == 3 && !section.persian => name.chars().take(3).collect(),
        Some(name) if long == 5 => name.chars().take(1).collect(),
        Some(name) => (*name).to_owned(),
        None => String::new(),
    };
    section.signs.iter().map(|sign| match sign {
        Sign::Text(t) => t.clone(),
        Sign::Year(1 | 2) => format!("{:02}", year.rem_euclid(100)),
        Sign::Year(_) => format!("{year:04}"),
        Sign::Month(n @ 1..=2) => two(month, *n),
        Sign::Month(n) => name(&months, month as usize - 1, *n),
        Sign::Day(n @ 1..=2) => two(day, *n),
        Sign::Day(n) => name(&names, weekday, (*n).min(4)),
        Sign::Hour(n) => two(if half { (hour + 11) % 12 + 1 } else { hour }, *n),
        Sign::Minute(n) => two(of_day / 60 % 60, *n),
        Sign::Second(n) => two(of_day % 60, *n),
        Sign::Part(n) => format!(".{rest:0n$}"),
        Sign::Half(short) => match (hour < 12, short) { (true, true) => "A", (false, true) => "P", (true, false) => "AM", (false, false) => "PM" }.into(),
        Sign::All(unit, long) => format!("{:0long$}", match unit { 'h' => seconds / 3600, 'm' => seconds / 60, _ => seconds }),
        Sign::Stroke => "/".into(),
        Sign::Point => ".".into(),
        Sign::Comma => ",".into(),
        Sign::Percent => "%".into(),
        Sign::Digit(c) => c.to_string(),
        Sign::General | Sign::Words | Sign::Power(_) => String::new(),
    }).collect()
}

impl Format {
    pub fn new(code: &str) -> Self {
        let code: Vec<char> = code.chars().take(1000).collect();
        let mut sections = Vec::new();
        let (mut from, mut at) = (0, 0);
        while at <= code.len() {
            match code.get(at) {
                None | Some(';') => {
                    sections.push(Section::new(&code[from..at]));
                    from = at + 1;
                }
                Some('\\') => at += 1,
                Some(open @ ('"' | '[')) => {
                    let close = if *open == '"' { '"' } else { ']' };
                    at += code[at + 1..].iter().position(|c| *c == close).map_or(code.len() - at - 1, |n| n + 1);
                }
                _ => {}
            }
            at += 1;
        }
        Self { sections }
    }

    /// `late` for the files whose first day is in the year 1904.
    pub fn number(&self, value: f64, late: bool) -> String {
        let count = self.sections.len().min(3);
        let minus = if value < 0.0 { "-" } else { "" };
        if self.sections[..count].iter().any(|s| s.only.is_some()) {
            // The one without a condition is for all others.
            let found = self.sections[..count].iter().find(|s| s.fits(value).unwrap_or(true));
            return found.map_or_else(|| plain(value), |s| format!("{}{}", if s.only.is_some_and(|o| o.1 <= 0.0) { "" } else { minus }, s.write(value.abs(), late)));
        }
        match (count, self.sections.first()) {
            (_, None) => plain(value),
            (2.., _) if value < 0.0 => self.sections[1].write(-value, late),
            (3, _) if value == 0.0 => self.sections[2].write(value, late),
            (_, Some(s)) if s.signs.is_empty() => if count == 1 { plain(value) } else { String::new() },
            (_, Some(s)) => format!("{minus}{}", s.write(value.abs(), late)),
        }
    }

    /// Words can have signs around them, too.
    pub fn words(&self, text: &str) -> String {
        let own = match self.sections.as_slice() {
            [.., last] if self.sections.len() == 4 || last.signs.contains(&Sign::Words) => last,
            _ => return text.to_owned(),
        };
        own.signs.iter().map(|s| match s { Sign::Text(t) => t.as_str(), Sign::Words => text, _ => "" }).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn one(value: f64, code: &str) -> String {
        Format::new(code).number(value, false)
    }

    #[test]
    fn plain_numbers_have_no_noise() {
        assert_eq!([0.1 + 0.2, 1234567.0, -2.5, 1e20, 1.5e-12, 100.0, 0.0001].map(plain), ["0.3", "1234567", "-2.5", "1E+20", "1.5E-12", "100", "0.0001"]);
        assert_eq!([one(3.0, "General"), one(-3.5, "General"), one(3.0, "")], ["3", "-3.5", "3"]);
    }

    #[test]
    fn numbers_are_written_as_in_excel() {
        for (value, code, text) in [
            (1234.5, "#,##0.00", "1,234.50"),
            (1234567.0, "#,##0", "1,234,567"),
            (0.0, "#,##0", "0"),
            (12.0, "000", "012"),
            (1234.0, "0000,000", "0,001,234"),
            (0.256, "0%", "26%"),
            (0.256, "0.0%", "25.6%"),
            (1.005, "0.00", "1.01"),
            (0.125, "0.00", "0.13"),
            (9.999, "0.00", "10.00"),
            (0.004, "0.00", "0.00"),
            (0.5, "#.##", ".5"),
            (5.0, "0.##", "5."),
            (-5.0, "0", "-5"),
            (-5.0, "0;(0)", "(5)"),
            (-5.0, "#,##0_);[Red](#,##0)", "(5)"),
            (0.0, "0;-0;\"none\"", "none"),
            (12500.0, "0.0,\"k\"", "12.5k"),
            (12_500_000.0, "0.0,,", "12.5"),
            (3.5, "[$€-407] #,##0.00", "€ 3.50"),
            (3.5, "\"$\"#,##0.00", "$3.50"),
            (12345.0, "0.00E+00", "1.23E+04"),
            (0.00012, "0.0E+0", "1.2E-4"),
            (99999.0, "0.0E+0", "1.0E+5"),
            (12345.0, "##0.0E+0", "12.3E+3"),
            (5551234.0, "000-0000", "555-1234"),
            (1.75, "# ?/?", "1 3/4"),
            (0.333, "# ?/?", "1/3"),
            (2.0, "# ?/?", "2"),
            (0.5, "# ??/16", "8/16"),
            (50.0, "[<100]\"few\";\"many\"", "few"),
            (500.0, "[<100]\"few\";\"many\"", "many"),
            (7.0, "0 \\k\\g", "7 kg"),
        ] {
            assert_eq!(one(value, code), text, "{value} as {code}");
        }
    }

    #[test]
    fn days_and_hours() {
        for (value, code, text) in [
            (45292.0, "yyyy-mm-dd", "2024-01-01"),
            (45292.0, "m/d/yy", "1/1/24"),
            (45292.0, "dddd, d mmmm yyyy", "Monday, 1 January 2024"),
            (45292.0, "ddd d-mmm", "Mon 1-Jan"),
            (45351.0, "dd/mm/yyyy", "29/02/2024"),
            (1.0, "yyyy-mm-dd", "1900-01-01"),
            (59.0, "yyyy-mm-dd", "1900-02-28"),
            (61.0, "yyyy-mm-dd", "1900-03-01"),
            (45292.5, "yyyy-mm-dd hh:mm", "2024-01-01 12:00"),
            (0.75, "h:mm AM/PM", "6:00 PM"),
            (0.0, "h:mm AM/PM", "12:00 AM"),
            (0.5 + 65.0 / 86400.0, "h:mm:ss", "12:01:05"),
            (65.0 / 86400.0, "mm:ss", "01:05"),
            (1.5, "[h]:mm", "36:00"),
            (1.25 / 86400.0, "ss.00", "01.25"),
            (45292.0 - 0.000_001, "yyyy-mm-dd hh:mm:ss", "2024-01-01 00:00:00"),
            (45371.0, "[$-fa-IR,16]yyyy/mm/dd;@", "1403/01/01"),
            (44276.0, "[$-3160429]d mmmm yyyy", "۱ فروردین ۱۴۰۰"),
        ] {
            assert_eq!(one(value, code), text, "{value} as {code}");
        }
        assert_eq!(Format::new("yyyy-mm-dd").number(0.0, true), "1904-01-01");
        assert_eq!(Format::new("dddd").number(0.0, true), "Friday");
    }

    #[test]
    fn words_and_nonsense() {
        assert_eq!([Format::new("0;0;0;\"<\"@\">\"").words("a"), Format::new(";;;").words("a"), Format::new("0").words("a"), Format::new("@").words("a")], ["<a>", "", "a", "a"]);
        for code in ["\"", "[", "\\", "_", "*", "[$", "[$-", "///", "0/", "/0", "E+", "E+0", "0E+", "??/??/??", "[<", "[<]0", ";", ";;;;;;", ",", ",,0", "0.0.0", "%%%", "@@", "yyyyyyyy", "mmmmmmm", "ss.0000000", "[hhhhhhhhhh]", "0/0", "?/0"] {
            for value in [0.0, 1.0, -1.5, 1e300, -1e300, 1e-300, 45000.123, f64::MAX, f64::MIN_POSITIVE] {
                Format::new(code).number(value, false);
                Format::new(code).words("سلام");
            }
        }
    }
}
