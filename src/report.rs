//! The saved report: one HTML file with no outside parts, readable on any phone.

use crate::i18n::{chosen, numerals, rtl, tr};
use crate::model::{Purpose, Results, Status, TestId, Verdict};
use crate::probe::specs::Specs;
use crate::ui::status_word;
use std::fmt::Write;
use std::path::PathBuf;
use windows::Win32::System::SystemInformation::GetLocalTime;

/// What the result means for this purpose: a headline, and a sentence below it.
pub fn verdict_text(results: &Results, purpose: Purpose) -> (&'static str, String) {
    let count = |s| results.seen(purpose, s).count();
    let (fail, warn) = (count(Status::Fail), count(Status::Warn));
    let (done, total) = results.progress(purpose);
    let left = total - done;
    // Whole sentences for one and for many, because other languages do not build them from parts.
    let say = |n: usize, one: &str, many: &str| if n == 1 { one.to_owned() } else { many.replace("{}", &n.to_string()) };
    match (results.verdict(purpose), purpose) {
        (Verdict::WalkAway, Purpose::Mine) => ("Something needs attention", say(fail, "1 part has a problem.", "{} parts have a problem.")),
        (Verdict::WalkAway, Purpose::Buying) => ("Do not buy it as it is", "It has a fault that is costly or impossible to repair.".into()),
        // The buyer reads this too, in the report.
        (Verdict::WalkAway, Purpose::Selling) => ("It has a serious fault", "It is costly or impossible to repair, and a buyer has to know of it.".into()),
        (Verdict::Unfinished, _) => {
            let mut text = say(left, "1 check to go.", "{} checks to go.");
            if fail + warn > 0 {
                text.push(' ');
                text += &match purpose {
                    Purpose::Buying => say(fail + warn, "1 thing to discuss so far.", "{} things to discuss so far."),
                    _ => say(fail + warn, "1 thing to know so far.", "{} things to know so far."),
                };
            }
            ("Not finished yet", text)
        }
        (Verdict::Negotiate, Purpose::Mine) => ("Healthy, with something to know", say(warn, "1 thing to keep an eye on.", "{} things to keep an eye on.")),
        (Verdict::Negotiate, Purpose::Buying) => {
            ("Agree on the price first", say(fail + warn, "It works, with 1 point to discuss.", "It works, with {} points to discuss."))
        }
        (Verdict::Negotiate, Purpose::Selling) => {
            ("It works, with something to know", say(fail + warn, "1 point that a buyer has to know of.", "{} points that a buyer has to know of."))
        }
        (Verdict::Good, _) => {
            let open = TestId::all().filter(|id| purpose.needs(*id) && results.open.contains_key(id)).count();
            match (count(Status::Skipped), open, purpose) {
                (0, 0, Purpose::Mine) => ("Your computer is healthy", "Nothing wrong was found.".into()),
                (0, 0, Purpose::Buying) => ("Good to buy", "Nothing wrong was found.".into()),
                (0, 0, Purpose::Selling) => ("In good condition", "Nothing wrong was found.".into()),
                (0, n, _) => (
                    "Nothing wrong found",
                    say(n, "1 check could not tell by itself. Look at it yourself.", "{} checks could not tell by themselves. Look at them yourself."),
                ),
                (n, ..) => (
                    "Nothing wrong found",
                    say(
                        n,
                        "1 check was skipped or is not on this computer. Make sure that is right.",
                        "{} checks were skipped or are not on this computer. Make sure that is right.",
                    ),
                ),
            }
        }
    }
}

/// The checks that the report lists: for the user's own computer those that ran by themselves, and what else was tried.
pub fn listed(results: &Results, purpose: Purpose) -> impl Iterator<Item = TestId> {
    TestId::all().filter(move |id| purpose.needs(*id) || purpose.counts(*id) && results.status(*id).is_some())
}

fn escape(text: &str) -> String {
    text.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

/// Translated, and safe to put in the page.
fn shown(text: &str) -> String {
    escape(&tr(text))
}

/// A report for a buyer goes to strangers, so it has no serial numbers. All that was found stays in it.
pub fn html(results: &Results, purpose: Purpose, specs: Option<&Specs>, when: &str) -> String {
    let (headline, reason) = verdict_text(results, purpose);
    let open = purpose != Purpose::Selling;
    let tone = match results.verdict(purpose) {
        Verdict::WalkAway => "fail",
        Verdict::Negotiate => "warn",
        Verdict::Good => "pass",
        Verdict::Unfinished => "skip",
    };
    let model = specs.map(Specs::title).unwrap_or_else(|| "Computer".into());
    let serial = specs.map(|s| s.serial.as_str()).unwrap_or_default();
    let mut body = String::new();
    for id in listed(results, purpose) {
        let Some(o) = results.outcomes.get(&id) else {
            let _ = write!(
                body,
                "<section><h2>{}<span class=\"tag skip\">{}</span></h2>{}</section>",
                tr(id.name()),
                tr("Not done"),
                results.open.get(&id).map(|why| format!("<p>{}</p>", shown(why))).unwrap_or_default()
            );
            continue;
        };
        let class = match o.status {
            Status::Pass => "pass",
            Status::Warn => "warn",
            Status::Fail => "fail",
            Status::Skipped => "skip",
        };
        let _ = write!(
            body,
            "<section><h2>{}<span class=\"tag {class}\">{}</span></h2><p>{}</p>",
            tr(id.name()),
            tr(status_word(o.status)),
            shown(&o.summary)
        );
        if let Some(note) = results.notes.get(&id).filter(|n| !n.trim().is_empty()) {
            let _ = write!(body, "<p class=\"note\">{} {}</p>", tr("Note:"), escape(note.trim()));
        }
        if !o.details.is_empty() {
            body.push_str("<table>");
            for (k, v) in o.details.iter().filter(|(k, _)| open || id != TestId::Specs || k != "Serial number") {
                let _ = write!(body, "<tr><th>{}</th><td>{}</td></tr>", shown(k), shown(v));
            }
            body.push_str("</table>");
        }
        body.push_str("</section>");
    }
    format!(
        r#"<!DOCTYPE html>
<html lang="{lang}" dir="{dir}"><head><meta charset="utf-8"><meta name="viewport" content="width=device-width, initial-scale=1">
<title>{title}</title>
<style>
{font}body{{margin:0;background:#eff4f3;color:#14211f;font:16px/1.5 Vazirmatn,"Segoe UI",system-ui,sans-serif}}
main{{max-width:760px;margin:0 auto;padding:32px 20px 64px}}
h1{{font-size:28px;margin:0}} h2{{font-size:18px;margin:0;display:flex;justify-content:space-between;align-items:center;gap:12px}}
.meta{{color:#566763;margin:4px 0 20px;overflow-wrap:anywhere}}
.verdict{{padding:18px 20px;border-radius:8px;margin-bottom:24px;color:#fff}} .verdict strong{{display:block;font-size:22px}}
.verdict.pass{{background:#1b7f45}} .verdict.warn{{background:#a35c00}} .verdict.fail{{background:#bf2f26}} .verdict.skip{{background:#566763}}
section{{background:#fff;border:1px solid #d0dcd9;border-radius:8px;padding:14px 18px;margin-bottom:10px;break-inside:avoid}}
section p{{margin:6px 0 0}} .note{{color:#566763}}
.tag{{font-size:13px;font-weight:600;white-space:nowrap}} .tag.pass{{color:#1b7f45}} .tag.warn{{color:#a35c00}} .tag.fail{{color:#bf2f26}} .tag.skip{{color:#566763}}
table{{border-collapse:collapse;margin-top:10px;width:100%;font-size:14px}}
th{{text-align:start;font-weight:400;color:#566763;width:38%;vertical-align:top;padding:3px 0;padding-inline-end:12px}} td{{padding:3px 0;overflow-wrap:anywhere}}
footer{{color:#566763;font-size:14px;margin-top:24px}}
@media print{{body{{background:#fff}} .verdict{{print-color-adjust:exact;-webkit-print-color-adjust:exact}}}}
</style></head><body><main>
<h1>{model}</h1><p class="meta">{meta}</p>
<div class="verdict {tone}"><strong>{headline}</strong>{reason}</div>
{body}
<footer>{footer}</footer>
</main></body></html>"#,
        font = if rtl() { font() } else { String::new() },
        lang = chosen().code(),
        dir = if rtl() { "rtl" } else { "ltr" },
        title = shown(&format!("Power Explorer report: {model}")),
        meta = shown(&if open {
            format!("Serial {}. Checked on {}.", if serial.is_empty() { "not set" } else { serial }, numerals(when))
        } else {
            format!("Checked on {}.", numerals(when))
        }),
        model = shown(&model),
        headline = tr(headline),
        reason = shown(&reason),
        footer = tr(if open {
            "Made by Power Explorer. Contains the serial numbers of this computer and its drives, so share it with care."
        } else {
            "Made by Power Explorer. The serial number was left out."
        }),
    )
}

/// The font of Farsi and Arabic goes into the page, so that it looks the same on the seller's phone.
fn font() -> String {
    const SIGNS: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut text = String::with_capacity(crate::ui::VAZIRMATN.len() * 4 / 3 + 200);
    text.push_str(r"@font-face{font-family:Vazirmatn;font-weight:100 900;src:url(data:font/ttf;base64,");
    for three in crate::ui::VAZIRMATN.chunks(3) {
        let bits = three.iter().enumerate().fold(0u32, |n, (i, b)| n | (*b as u32) << (16 - 8 * i));
        for i in 0..4 {
            text.push(if i <= three.len() { SIGNS[(bits >> (18 - 6 * i)) as usize & 63] as char } else { '=' });
        }
    }
    text + r")}"
}

/// `2026-12-19 14:05`
pub fn now() -> String {
    let t = unsafe { GetLocalTime() };
    format!("{:04}-{:02}-{:02} {:02}:{:02}", t.wYear, t.wMonth, t.wDay, t.wHour, t.wMinute)
}

/// Saves in Documents, in a folder of its own.
pub fn save(results: &Results, purpose: Purpose, specs: Option<&Specs>) -> Result<PathBuf, String> {
    let when = now();
    let page = html(results, purpose, specs, &when);
    let model = specs.map(Specs::title).unwrap_or_else(|| "Computer".into());
    let folder = crate::places::reports().ok_or("No folder to save in.")?;
    let path = folder.join(format!("{} {}.html", safe_name(&model), when.replace(':', "-")));
    std::fs::create_dir_all(&folder)
        .and_then(|()| std::fs::write(&path, &page))
        .map(|()| path)
        .map_err(|e| format!("The report could not be saved: {e}"))
}

fn safe_name(text: &str) -> String {
    let clean: String = text
        .chars()
        .map(|c| if c.is_alphanumeric() || " -_()".contains(c) { c } else { '-' })
        .take(60)
        .collect();
    let clean = clean.trim().to_owned();
    if clean.is_empty() { "Computer".into() } else { clean }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Outcome;

    #[test]
    fn text_from_the_computer_cannot_inject_html() {
        let mut r = Results::default();
        r.set(TestId::Camera, Outcome::new(Status::Warn, "<script>x</script>").detail("A&B", "\"q\""));
        r.notes.insert(TestId::Camera, "<b>bold</b>".into());
        let page = html(&r, Purpose::Buying, None, "today");
        assert!(!page.contains("<script>") && !page.contains("<b>"));
        assert!(page.contains("&lt;script&gt;") && page.contains("A&amp;B"));
    }

    #[test]
    fn a_report_for_a_buyer_has_no_serial_number_but_every_fault() {
        let specs = Specs { serial: "SN-4711".into(), ..Default::default() };
        let mut r = Results::default();
        r.set(TestId::Specs, Outcome::new(Status::Pass, "").detail("Serial number", "SN-4711").detail("Memory", "16 GB"));
        r.set(TestId::Memory, Outcome::new(Status::Fail, "It has errors."));
        let page = |purpose| html(&r, purpose, Some(&specs), "today");
        assert!(page(Purpose::Mine).contains("SN-4711") && page(Purpose::Buying).contains("SN-4711"));
        let sold = page(Purpose::Selling);
        assert!(!sold.contains("SN-4711") && sold.contains("16 GB") && sold.contains("It has errors.") && sold.contains("It has a serious fault"));
        assert!(!page(Purpose::Mine).contains("buy"));
    }

    #[test]
    fn skipping_everything_is_not_good_to_buy() {
        let mut r = Results::default();
        for id in TestId::all() {
            r.set(id, Outcome::new(Status::Skipped, ""));
        }
        let of = |purpose| verdict_text(&r, purpose);
        assert!(Purpose::ALL.iter().all(|p| of(*p).0 == "Nothing wrong found"));
        assert!(of(Purpose::Buying).1.contains("18 checks were skipped"));
    }

    #[test]
    fn unfinished_checks_are_listed() {
        let page = html(&Results::default(), Purpose::Buying, None, "today");
        assert_eq!(page.matches("Not done").count(), Results::total());
        assert!(page.contains("18 checks to go."));
    }

    #[test]
    fn file_names_are_safe() {
        assert_eq!(safe_name("HP 15\" / x360: A"), "HP 15- - x360- A");
        assert_eq!(safe_name("  "), "Computer");
    }
}
