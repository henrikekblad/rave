//! The layout of the mails Rave sends people about a time (a booking's
//! booker; meeting polls could use it too), in the reader's language
//! (`crate::mail_text`): one [`Letter`] gives both the
//! plain text and an HTML part that says the same, sent together as
//! `multipart/alternative` (the outbox's `html_body`).
//!
//! The HTML is deliberately plain so it reads the same in Gmail, Outlook
//! and Apple Mail: tables for layout and inline styles only (no `<style>`
//! block, which some clients drop), no images, fonts or anything else
//! fetched from elsewhere, and nothing that tracks. It is a light card with
//! dark text set on every element, so a client in dark mode that inverts
//! or keeps the colours still shows it readable. Every text in it (the
//! page's title, the booker's answers, the links) is HTML-escaped: a
//! letter holds text, never markup.

/// One mail's words: what it is about, when, what the reader chose, and
/// the links they may follow.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Letter {
    /// The language it is written in (`mail_text`; `en` when empty), for
    /// the HTML's `lang`.
    pub lang: &'static str,
    /// What the mail is about (a booking page's title).
    pub heading: String,
    /// The time with its zone (`mail_text::Texts::when`), shown large.
    pub when: Option<String>,
    /// `Hello,` or `Hello Dana,`.
    pub greeting: String,
    /// What happened, a paragraph each.
    pub lead: Vec<String>,
    /// (label, value) rows: the service and other answers. A value may
    /// have several lines.
    pub rows: Vec<(String, String)>,
    /// (label, address): the links, as buttons with the address below.
    pub links: Vec<(String, String)>,
    /// Small print after the links, a paragraph each.
    pub after: Vec<String>,
}

/// `s` as HTML text or an attribute value in double quotes.
pub fn escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            c => out.push(c),
        }
    }
    out
}

/// Lines of text as HTML: escaped, a `<br>` at each line break.
fn lines(s: &str) -> String {
    s.lines().map(escape).collect::<Vec<_>>().join("<br>")
}

const FONT: &str = "font-family:-apple-system,BlinkMacSystemFont,'Segoe UI',Roboto,Helvetica,Arial,sans-serif;";
const INK: &str = "#1f2328";
const MUTED: &str = "#57606a";
const LINE: &str = "#d8dee4";
const PAGE: &str = "#f3f4f6";
const CARD: &str = "#ffffff";
const BUTTON: &str = "#1a56c4";

impl Letter {
    /// The plain text: the greeting and what happened, then the heading
    /// and time, the rows, the links (`label: address`) and the small print.
    pub fn text(&self) -> String {
        let mut t = format!("{}\r\n\r\n", self.greeting);
        for p in &self.lead {
            t.push_str(&format!("{p}\r\n\r\n"));
        }
        t.push_str(&format!("{}\r\n", self.heading));
        if let Some(when) = &self.when {
            t.push_str(&format!("{when}\r\n"));
        }
        if !self.rows.is_empty() {
            t.push_str("\r\n");
            for (label, value) in &self.rows {
                let value = value.lines().collect::<Vec<_>>().join("\r\n");
                if value.contains('\n') {
                    t.push_str(&format!("{label}:\r\n{value}\r\n"));
                } else {
                    t.push_str(&format!("{label}: {value}\r\n"));
                }
            }
        }
        for (label, url) in &self.links {
            t.push_str(&format!("\r\n{label}: {url}\r\n"));
        }
        for p in &self.after {
            t.push_str(&format!("\r\n{p}\r\n"));
        }
        t
    }

    /// The HTML part: the same as [`Letter::text`], laid out as a card.
    pub fn html(&self) -> String {
        let mut h = String::new();
        let lang = if self.lang.is_empty() { "en" } else { self.lang };
        h.push_str(&format!("<!DOCTYPE html>\n<html lang=\"{}\"><head><meta charset=\"utf-8\">", escape(lang)));
        h.push_str("<meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">");
        h.push_str("<meta name=\"color-scheme\" content=\"light\"><meta name=\"supported-color-schemes\" content=\"light\">");
        h.push_str(&format!("<title>{}</title></head>\n", escape(&self.heading)));
        h.push_str(&format!("<body style=\"margin:0;padding:0;background-color:{PAGE};color:{INK};\">\n"));
        h.push_str(&format!(
            "<table role=\"presentation\" width=\"100%\" cellpadding=\"0\" cellspacing=\"0\" border=\"0\" style=\"background-color:{PAGE};\"><tr><td align=\"center\" style=\"padding:24px 12px;\">\n"
        ));
        h.push_str(&format!(
            "<table role=\"presentation\" width=\"100%\" cellpadding=\"0\" cellspacing=\"0\" border=\"0\" style=\"max-width:560px;background-color:{CARD};border:1px solid {LINE};border-radius:8px;\">\n"
        ));
        // What and when.
        h.push_str(&format!("<tr><td style=\"padding:24px 28px 4px 28px;{FONT}\">"));
        h.push_str(&format!("<h1 style=\"margin:0;font-size:20px;line-height:28px;font-weight:600;color:{INK};\">{}</h1>", escape(&self.heading)));
        if let Some(when) = &self.when {
            h.push_str(&format!("<p style=\"margin:8px 0 0 0;font-size:17px;line-height:24px;font-weight:600;color:{INK};\">{}</p>", escape(when)));
        }
        h.push_str("</td></tr>\n");
        // The greeting and what happened.
        h.push_str(&format!("<tr><td style=\"padding:16px 28px 4px 28px;{FONT}font-size:15px;line-height:22px;color:{INK};\">"));
        h.push_str(&format!("<p style=\"margin:0 0 12px 0;color:{INK};\">{}</p>", escape(&self.greeting)));
        for p in &self.lead {
            h.push_str(&format!("<p style=\"margin:0 0 12px 0;color:{INK};\">{}</p>", lines(p)));
        }
        h.push_str("</td></tr>\n");
        if !self.rows.is_empty() {
            h.push_str(&format!(
                "<tr><td style=\"padding:0 28px 16px 28px;{FONT}\"><table role=\"presentation\" width=\"100%\" cellpadding=\"0\" cellspacing=\"0\" border=\"0\" style=\"border-collapse:collapse;\">"
            ));
            for (label, value) in &self.rows {
                h.push_str(&format!(
                    "<tr><td valign=\"top\" style=\"padding:8px 12px 8px 0;border-top:1px solid {LINE};width:35%;font-size:13px;line-height:20px;color:{MUTED};\">{}</td>\
                     <td valign=\"top\" style=\"padding:8px 0;border-top:1px solid {LINE};font-size:14px;line-height:20px;color:{INK};\">{}</td></tr>",
                    escape(label),
                    lines(value)
                ));
            }
            h.push_str("</table></td></tr>\n");
        }
        if !self.links.is_empty() {
            h.push_str(&format!("<tr><td style=\"padding:4px 28px 8px 28px;{FONT}\">"));
            for (label, url) in &self.links {
                h.push_str(&format!(
                    "<table role=\"presentation\" cellpadding=\"0\" cellspacing=\"0\" border=\"0\" style=\"margin:0 0 6px 0;\"><tr><td style=\"border-radius:6px;background-color:{BUTTON};\">\
                     <a href=\"{url}\" style=\"display:inline-block;padding:10px 18px;font-size:15px;line-height:20px;font-weight:600;color:#ffffff;text-decoration:none;border-radius:6px;\">{label}</a>\
                     </td></tr></table>\
                     <p style=\"margin:0 0 14px 0;font-size:12px;line-height:18px;color:{MUTED};word-break:break-all;\">{url}</p>",
                    url = escape(url),
                    label = escape(label)
                ));
            }
            h.push_str("</td></tr>\n");
        }
        if !self.after.is_empty() {
            h.push_str(&format!("<tr><td style=\"padding:4px 28px 20px 28px;{FONT}font-size:13px;line-height:20px;color:{MUTED};\">"));
            for p in &self.after {
                h.push_str(&format!("<p style=\"margin:0 0 8px 0;color:{MUTED};\">{}</p>", lines(p)));
            }
            h.push_str("</td></tr>\n");
        }
        h.push_str("</table>\n</td></tr></table>\n</body></html>\n");
        h
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn letter() -> Letter {
        Letter {
            lang: "",
            heading: "Tea & <script>alert(1)</script>".into(),
            when: Some("Monday 1 March 2027, 09:00–10:00 (Europe/Stockholm)".into()),
            greeting: "Hello,".into(),
            lead: vec!["Your booking is confirmed.".into()],
            rows: vec![("Service".into(), "Cut & <b>dry</b>".into()), ("Notes".into(), "Line one\nLine two".into())],
            links: vec![("Cancel or move".into(), "https://rave.example.com/b/abc#m=1.x\"&y".into())],
            after: vec!["If you did not ask for this booking, ignore this mail.".into()],
        }
    }

    #[test]
    fn every_text_is_escaped_in_the_html() {
        let h = letter().html();
        assert!(!h.contains("<script>") && !h.contains("<b>"), "{h}");
        assert!(h.contains("Tea &amp; &lt;script&gt;alert(1)&lt;/script&gt;"), "{h}");
        assert!(h.contains("Cut &amp; &lt;b&gt;dry&lt;/b&gt;") && h.contains("Line one<br>Line two"), "{h}");
        assert!(h.contains("href=\"https://rave.example.com/b/abc#m=1.x&quot;&amp;y\""), "{h}");
        assert!(!h.contains("<img") && !h.contains("<style") && !h.contains("http://"), "nothing fetched from elsewhere: {h}");
        assert!(h.contains("<html lang=\"en\">"), "{h}");
        assert!(Letter { lang: "de", ..letter() }.html().contains("<html lang=\"de\">"));
    }

    #[test]
    fn the_text_says_the_same() {
        let t = letter().text();
        assert!(t.starts_with("Hello,\r\n\r\nYour booking is confirmed.\r\n"), "{t}");
        assert!(t.contains("Tea & <script>alert(1)</script>\r\nMonday 1 March 2027"), "{t}");
        assert!(t.contains("Service: Cut & <b>dry</b>\r\nNotes:\r\nLine one\r\nLine two\r\n"), "{t}");
        assert!(t.contains("\r\nCancel or move: https://rave.example.com/b/abc#m=1.x\"&y\r\n"), "{t}");
    }
}
