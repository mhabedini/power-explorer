//! The numbers before the parts of a list, as each language and taste has them.

/// `kind` as Word names it. LibreOffice and PowerPoint are turned into these names first.
pub fn number(n: u32, kind: &str) -> String {
    let of = |all: &str| {
        let all: Vec<char> = all.chars().filter(|c| !c.is_whitespace()).collect();
        let n = n.max(1) as usize - 1;
        // After the last letter they are doubled, as in Word.
        all[n % all.len()].to_string().repeat((n / all.len() + 1).min(5))
    };
    match kind {
        "none" => String::new(),
        "decimalZero" => format!("{n:02}"),
        "lowerLetter" => of("abcdefghijklmnopqrstuvwxyz"),
        "upperLetter" => of("ABCDEFGHIJKLMNOPQRSTUVWXYZ"),
        "lowerRoman" => roman(n).to_lowercase(),
        "upperRoman" => roman(n),
        "arabicAlpha" => of("ابتثجحخدذرزسشصضطظعغفقكلمنهوي"),
        "arabicAbjad" => of("ابجدهوزحطيكلمنسعفصقرشتثخذضظغ"),
        "persianAlpha" => of("آبپتثجچحخدذرزژسشصضطظعغفقکگلمنوهی"),
        "hindiNumbers" => n.to_string().chars().filter_map(|c| char::from_u32('۰' as u32 + c.to_digit(10)?)).collect(),
        "ordinal" => format!("{n}."),
        _ => n.to_string(),
    }
}

fn roman(mut n: u32) -> String {
    const SIGNS: [(u32, &str); 13] = [(1000, "M"), (900, "CM"), (500, "D"), (400, "CD"), (100, "C"), (90, "XC"), (50, "L"), (40, "XL"), (10, "X"), (9, "IX"), (5, "V"), (4, "IV"), (1, "I")];
    if n > 4999 {
        return n.to_string();
    }
    let mut out = String::new();
    for (value, sign) in SIGNS {
        while n >= value {
            out += sign;
            n -= value;
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::number;

    #[test]
    fn numbers_of_lists() {
        let all = [(4, "lowerRoman"), (1994, "upperRoman"), (27, "lowerLetter"), (3, "arabicAbjad"), (12, "hindiNumbers"), (7, "decimalZero"), (0, "upperLetter"), (9, "what"), (u32::MAX, "upperRoman")];
        assert_eq!(all.map(|(n, kind)| number(n, kind)), ["iv", "MCMXCIV", "aa", "ج", "۱۲", "07", "A", "9", "4294967295"]);
    }
}
