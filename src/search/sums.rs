//! Sums and units, worked out while they are typed.

use super::text::folded;

/// An answer: what is shown, and what is copied.
#[derive(Clone, Debug, PartialEq)]
pub struct Answer {
    pub shown: String,
    pub copied: String,
}

pub fn answer(typed: &str) -> Option<Answer> {
    if typed.len() > 200 {
        return None;
    }
    let text = folded(typed).replace(['×', '✕'], "*").replace('÷', "/").replace('−', "-").replace('٫', ".").replace(['٬', '،'], ",").replace('٪', "%");
    let text = text.trim().trim_end_matches('=').trim_end();
    if let Some(answer) = units(text) {
        return Some(answer);
    }
    // A number alone is no sum, and "2026-12" may be a name, but there is no harm in both.
    let is_sum = text.contains(|c| "+*/^%(".contains(c)) || text.trim_start_matches('-').contains('-') || text.starts_with("sqrt");
    if !is_sum || !text.contains(|c: char| c.is_ascii_digit()) {
        return None;
    }
    let mut sum = Sum { left: text, depth: 0 };
    let value = sum.total()?;
    if !sum.left.trim_start().is_empty() || !value.is_finite() {
        return None;
    }
    Some(Answer { shown: figure(value, true), copied: figure(value, false) })
}

/// A number without needless zeros, and in groups of three when it is `shown`.
fn figure(value: f64, shown: bool) -> String {
    if value != 0.0 && (value.abs() >= 1e15 || value.abs() < 1e-9) {
        return format!("{value:.6e}");
    }
    // As many places as a number of this size can have without showing its rounding.
    let whole = value.abs().max(1.0).log10() as usize + 1;
    let text = format!("{value:.*}", 14usize.saturating_sub(whole).min(10));
    let text = if text.contains('.') { text.trim_end_matches('0').trim_end_matches('.') } else { &text };
    let text = if text == "-0" { "0" } else { text };
    if !shown {
        return text.to_owned();
    }
    let (sign, text) = text.strip_prefix('-').map_or(("", text), |t| ("-", t));
    let (whole, rest) = text.split_once('.').map_or((text, String::new()), |(w, r)| (w, format!(".{r}")));
    let mut grouped = String::new();
    for (i, c) in whole.chars().enumerate() {
        if i > 0 && (whole.len() - i) % 3 == 0 {
            grouped.push(',');
        }
        grouped.push(c);
    }
    format!("{sign}{grouped}{rest}")
}

/// "1,234,567".
pub fn count(n: u64) -> String {
    figure(n as f64, true)
}

struct Sum<'a> {
    left: &'a str,
    depth: u32,
}

/// A value, and whether it was written with a percent sign.
type Part = (f64, bool);

impl Sum<'_> {
    fn take(&mut self, what: &str) -> bool {
        self.left = self.left.trim_start();
        match self.left.strip_prefix(what) {
            Some(rest) => {
                self.left = rest;
                true
            }
            None => false,
        }
    }

    fn total(&mut self) -> Option<f64> {
        let (mut all, mut percent) = self.product()?;
        loop {
            let sign = if self.take("+") {
                1.0
            } else if self.take("-") {
                -1.0
            } else {
                return Some(if percent { all / 100.0 } else { all });
            };
            if percent {
                all /= 100.0;
                percent = false;
            }
            let (value, of_all) = self.product()?;
            // "200 + 10%" is 220, as on every pocket calculator.
            all += sign * if of_all { all * value / 100.0 } else { value };
        }
    }

    fn product(&mut self) -> Option<Part> {
        let (mut all, mut percent) = self.power()?;
        loop {
            let divide = if self.take("*") {
                false
            } else if self.take("/") {
                true
            } else if self.left.starts_with('(') {
                false
            } else {
                return Some((all, percent));
            };
            let plain = |(v, p): Part| if p { v / 100.0 } else { v };
            let value = plain(self.power()?);
            all = plain((all, percent));
            percent = false;
            all = if divide { all / value } else { all * value };
        }
    }

    fn power(&mut self) -> Option<Part> {
        if self.take("-") {
            return self.power().map(|(v, p)| (-v, p));
        }
        if self.take("+") {
            return self.power();
        }
        let base = self.value()?;
        let value = if self.take("^") || self.take("**") {
            let (value, percent) = self.power()?;
            base.powf(if percent { value / 100.0 } else { value })
        } else {
            base
        };
        Some((value, self.take("%")))
    }

    fn value(&mut self) -> Option<f64> {
        self.depth += 1;
        if self.depth > 100 {
            return None;
        }
        self.left = self.left.trim_start();
        if self.take("sqrt") {
            return self.value().map(f64::sqrt);
        }
        if self.take("pi") {
            return Some(std::f64::consts::PI);
        }
        if self.take("(") {
            let all = self.total()?;
            // The last bracket may still be missing while it is typed.
            return (self.take(")") || self.left.is_empty()).then_some(all);
        }
        let end = self.left.find(|c: char| !c.is_ascii_digit() && c != '.' && c != ',').unwrap_or(self.left.len());
        let (number, rest) = self.left.split_at(end);
        self.left = rest;
        read_number(number)
    }
}

/// "1,250.5". A comma that does not stand before three figures is refused, as it may mean a point.
fn read_number(text: &str) -> Option<f64> {
    let (whole, _) = text.split_once('.').unwrap_or((text, ""));
    let mut groups = whole.split(',');
    let first = groups.next()?;
    if whole.contains(',') && (first.is_empty() || first.len() > 3 || !groups.all(|g| g.len() == 3)) {
        return None;
    }
    text.replace(',', "").parse().ok()
}

// --- Units ---

struct Unit {
    /// What can be typed. The first is shown.
    names: &'static [&'static str],
    /// How many of the first unit of its kind it is.
    size: f64,
    /// What it is turned into when nothing else is asked.
    to: &'static str,
}

const fn unit(names: &'static [&'static str], size: f64, to: &'static str) -> Unit {
    Unit { names, size, to }
}

/// Units of one kind can be turned into each other.
const KINDS: [&[Unit]; 6] = [
    &[
        unit(&["m", "meter", "meters", "metre", "metres", "متر"], 1.0, "ft"),
        unit(&["km", "kilometer", "kilometers", "kilometre", "kilometres", "کیلومتر"], 1000.0, "mi"),
        unit(&["cm", "centimeter", "centimeters", "سانتیمتر", "سانت"], 0.01, "in"),
        unit(&["mm", "millimeter", "millimeters", "میلیمتر"], 0.001, "in"),
        unit(&["mi", "mile", "miles", "مایل"], 1609.344, "km"),
        unit(&["yd", "yard", "yards", "یارد"], 0.9144, "m"),
        unit(&["ft", "foot", "feet", "فوت"], 0.3048, "m"),
        unit(&["in", "inch", "inches", "اینچ"], 0.0254, "cm"),
    ],
    &[
        unit(&["kg", "kilo", "kilos", "kilogram", "kilograms", "کیلو", "کیلوگرم"], 1.0, "lb"),
        unit(&["g", "gram", "grams", "گرم"], 0.001, "oz"),
        unit(&["t", "ton", "tons", "tonne", "tonnes", "تن"], 1000.0, "lb"),
        unit(&["lb", "lbs", "pound", "pounds", "پوند"], 0.453_592_37, "kg"),
        unit(&["oz", "ounce", "ounces", "اونس"], 0.028_349_523_125, "g"),
    ],
    &[
        unit(&["l", "liter", "liters", "litre", "litres", "لیتر"], 1.0, "gal"),
        unit(&["ml", "milliliter", "milliliters", "میلیلیتر"], 0.001, "floz"),
        unit(&["gal", "gallon", "gallons", "گالن"], 3.785_411_784, "l"),
        unit(&["floz"], 0.029_573_529_562_5, "ml"),
    ],
    &[
        unit(&["km/h", "kmh", "kph"], 1.0, "mph"),
        unit(&["mph"], 1.609_344, "km/h"),
        unit(&["m/s"], 3.6, "km/h"),
        unit(&["kn", "knot", "knots"], 1.852, "km/h"),
    ],
    // As Windows counts them: 1024 of one make the next.
    &[
        unit(&["mb"], 1.0, "gb"),
        unit(&["b", "bytes", "byte"], 1.0 / 1_048_576.0, "mb"),
        unit(&["kb"], 1.0 / 1024.0, "mb"),
        unit(&["gb"], 1024.0, "mb"),
        unit(&["tb"], 1_048_576.0, "gb"),
    ],
    &[
        unit(&["min", "minute", "minutes", "دقیقه"], 1.0, "h"),
        unit(&["s", "sec", "second", "seconds", "ثانیه"], 1.0 / 60.0, "min"),
        unit(&["h", "hour", "hours", "ساعت"], 60.0, "min"),
        unit(&["day", "days", "روز"], 1440.0, "h"),
        unit(&["week", "weeks", "هفته"], 10_080.0, "day"),
    ],
];

fn show_unit(name: &str) -> String {
    match name {
        "b" | "kb" | "mb" | "gb" | "tb" | "l" => name.to_uppercase(),
        "floz" => "fl oz".into(),
        name => name.into(),
    }
}

/// "25 km", "25 km to mi", "100 f in c".
fn units(text: &str) -> Option<Answer> {
    let text = text.replace("fl oz", "floz");
    let end = text.find(|c: char| !c.is_ascii_digit() && !".,-+ ".contains(c))?;
    let value = {
        let number = text[..end].trim();
        let (sign, number) = number.strip_prefix('-').map_or((1.0, number), |n| (-1.0, n));
        sign * read_number(number)?
    };
    let mut words = text[end..].split_whitespace();
    let from = words.next()?.trim_start_matches('°');
    let to = match (words.next(), words.next(), words.next()) {
        (None, ..) => None,
        (Some("to" | "in" | "as" | "به" | "="), Some(to), None) => Some(to.trim_start_matches('°')),
        _ => return None,
    };
    if let Some(answer) = heat(value, from, to) {
        return Some(answer);
    }
    let kind = KINDS.iter().find(|k| k.iter().any(|u| u.names.contains(&from)))?;
    let find = |name: &str| kind.iter().find(|u| u.names.contains(&name));
    let from = find(from)?;
    let to = find(to.unwrap_or(from.to))?;
    let value = value * from.size / to.size;
    // Four figures that matter are plenty here.
    let places = (4 - value.abs().max(1e-6).log10().floor() as i32).clamp(0, 8);
    let value = (value * 10f64.powi(places)).round() / 10f64.powi(places);
    Some(Answer { shown: format!("{} {}", figure(value, true), show_unit(to.names[0])), copied: figure(value, false) })
}

fn heat(value: f64, from: &str, to: Option<&str>) -> Option<Answer> {
    let kind = |name: &str| match name {
        "c" | "celsius" => Some('C'),
        "f" | "fahrenheit" => Some('F'),
        "k" | "kelvin" => Some('K'),
        _ => None,
    };
    let from = kind(from)?;
    let to = match to {
        Some(to) => kind(to)?,
        None => if from == 'C' { 'F' } else { 'C' },
    };
    let celsius = match from {
        'F' => (value - 32.0) / 1.8,
        'K' => value - 273.15,
        _ => value,
    };
    let value = match to {
        'F' => celsius * 1.8 + 32.0,
        'K' => celsius + 273.15,
        _ => celsius,
    };
    let value = (value * 100.0).round() / 100.0;
    Some(Answer { shown: format!("{} °{to}", figure(value, true)), copied: figure(value, false) })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn shown(typed: &str) -> String {
        answer(typed).map_or("-".into(), |a| a.shown)
    }

    #[test]
    fn sums() {
        for (typed, wanted) in [
            ("2+2", "4"),
            ("1250 * 12%", "150"),
            ("200 + 10%", "220"),
            ("200 - 10%", "180"),
            ("2 + 3 * 4", "14"),
            ("(2+3)*4", "20"),
            ("2(3+4)", "14"),
            ("2^3^2", "512"),
            ("-2^2", "-4"),
            ("0.1+0.2", "0.3"),
            ("10/3", "3.3333333333"),
            ("1,250.5 * 2", "2,501"),
            ("1000000*1000", "1,000,000,000"),
            ("۱۲ × ۳", "36"),
            ("sqrt(16)", "4"),
            ("5 - 8 =", "-3"),
            ("(2+3", "5"),
            // Not sums, or not yet.
            ("2+", "-"),
            ("1/0", "-"),
            ("1250", "-"),
            ("-5", "-"),
            ("holiday", "-"),
            ("2026-12-report", "-"),
            ("1,5 + 1", "-"),
            ("a+b", "-"),
            ("%", "-"),
        ] {
            assert_eq!(shown(typed), wanted, "{typed}");
        }
        assert_eq!(answer("1000*1000").unwrap().copied, "1000000");
        assert!(answer(&"(".repeat(190)).is_none());
        assert!(answer(&format!("1+{}1", "-".repeat(180))).is_some());
    }

    #[test]
    fn units_are_turned() {
        for (typed, wanted) in [
            ("25 km", "15.534 mi"),
            ("25km to m", "25,000 m"),
            ("70 kg in lb", "154.32 lb"),
            ("100 f", "37.78 °C"),
            ("-40 c", "-40 °F"),
            ("2 tb", "2,048 GB"),
            ("90 min", "1.5 h"),
            ("5 کیلومتر", "3.1069 mi"),
            ("۵ کیلومتر به متر", "5,000 m"),
            ("100 km/h", "62.137 mph"),
            // Of another kind, or no unit.
            ("5 km to kg", "-"),
            ("5 apples", "-"),
            ("km", "-"),
        ] {
            assert_eq!(shown(typed), wanted, "{typed}");
        }
    }

    #[test]
    fn every_unit_leads_to_one_that_is_there() {
        for kind in KINDS {
            for unit in kind {
                assert!(kind.iter().any(|u| u.names[0] == unit.to), "{}", unit.names[0]);
                assert!(unit.names.iter().all(|n| folded(n) == *n), "{}", unit.names[0]);
            }
        }
    }
}
