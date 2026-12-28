//! The search box's syntax that mail and Files share: tokens (quoted
//! values kept whole, a Files date range `[A to B]` too), `operator:value`,
//! and the date expressions of `date:`, `after:` and `before:`. The mail
//! search (the server's `search::mail`) and the Files search
//! (rave-files-app's `files::query`) parse with these.

/// Tokenize a query string, respecting quoted values attached to operators.
/// For example: `from:"John Doe" hello world` yields
/// `["from:John Doe", "hello", "world"]`.
pub fn tokenize_query(input: &str) -> Vec<String> {
    tokenize(input, false)
}

/// [`tokenize_query`], and a `[...]` right after a date operator's colon
/// ([`RANGE_OPERATORS`]) stays in the token whole, blanks and all (the Files
/// search's date ranges, `created:[-1 month to now]`). The brackets stay in
/// the value.
pub fn tokenize_query_brackets(input: &str) -> Vec<String> {
    tokenize(input, true)
}

/// The operators whose value may be a `[A to B]` range: after any other
/// one a `[` is an ordinary character (`name:[draft tag:bills` keeps its
/// `tag:`). Mirrored in the frontend's `search-parser.ts`.
const RANGE_OPERATORS: [&str; 4] = ["date", "created", "added", "modified"];

/// Whether `current` (a token so far) is a range operator and its colon.
fn opens_range(current: &str) -> bool {
    let Some(op) = current.strip_suffix(':') else { return false };
    let op = op.strip_prefix('-').unwrap_or(op);
    RANGE_OPERATORS.iter().any(|r| op.eq_ignore_ascii_case(r))
}

fn tokenize(input: &str, brackets: bool) -> Vec<String> {
    let mut tokens = Vec::new();
    let mut chars = input.chars().peekable();
    let mut current = String::new();

    while let Some(&ch) = chars.peek() {
        if ch.is_whitespace() {
            if !current.is_empty() {
                tokens.push(std::mem::take(&mut current));
            }
            chars.next();
        } else if ch == '"' {
            // Start of a quoted section
            chars.next(); // consume opening quote
            while let Some(&qch) = chars.peek() {
                if qch == '"' {
                    chars.next(); // consume closing quote
                    break;
                }
                current.push(qch);
                chars.next();
            }
        } else if ch == '[' && brackets && opens_range(&current) {
            // Up to the closing bracket (or the end).
            for bch in chars.by_ref() {
                current.push(bch);
                if bch == ']' {
                    break;
                }
            }
        } else {
            current.push(ch);
            chars.next();
        }
    }

    if !current.is_empty() {
        tokens.push(current);
    }

    tokens
}

/// Split a token into (operator, value) if it matches `operator:value` pattern.
pub fn split_operator(token: &str) -> Option<(String, String)> {
    if let Some(colon_pos) = token.find(':') {
        let op = &token[..colon_pos];
        let val = &token[colon_pos + 1..];
        // Only treat as operator if the operator part is alphabetic and value is non-empty
        if !op.is_empty() && op.chars().all(|c| c.is_ascii_alphabetic()) && !val.is_empty() {
            return Some((op.to_string(), val.to_string()));
        }
    }
    None
}

fn is_leap_year(y: i64) -> bool {
    (y % 4 == 0 && y % 100 != 0) || y % 400 == 0
}

fn now_epoch() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs() as i64
}

/// Epoch of Jan 1 00:00:00 UTC for the given year.
fn year_to_epoch(year: i64) -> Option<i64> {
    if year < 1970 { return None; }
    let days: i64 = (1970..year).map(|y| if is_leap_year(y) { 366 } else { 365 }).sum();
    Some(days * 86_400)
}

/// Epoch of the 1st of the given month at 00:00:00 UTC.
fn month_to_epoch(year: i64, month: i64) -> Option<i64> {
    if !(1..=12).contains(&month) { return None; }
    let year_start = year_to_epoch(year)?;
    let days_per_month: [i64; 12] = [31, 28 + i64::from(is_leap_year(year)), 31, 30, 31, 30, 31, 31, 30, 31, 30, 31];
    let offset: i64 = days_per_month.iter().take((month - 1) as usize).sum();
    Some(year_start + offset * 86_400)
}

/// Epoch of the given day at 00:00:00 UTC.
fn day_to_epoch(year: i64, month: i64, day: i64) -> Option<i64> {
    if !(1..=31).contains(&day) { return None; }
    Some(month_to_epoch(year, month)? + (day - 1) * 86_400)
}

/// Parse a date expression into a (start, end) epoch range for the `date:` operator.
/// Supports: YYYY, YYYY-MM, YYYY-MM-DD, MM/DD/YYYY, MM/YYYY, today, yesterday,
/// last-week, last-month.
pub fn parse_date_range(date_str: &str) -> Option<(i64, i64)> {
    let s = date_str.trim().to_lowercase();

    // Year only: date:2022 → full year
    if s.len() == 4 && s.chars().all(|c| c.is_ascii_digit()) {
        let year: i64 = s.parse().ok()?;
        let start = year_to_epoch(year)?;
        let end = year_to_epoch(year + 1)? - 1;
        return Some((start, end));
    }

    if s.contains('-') {
        let parts: Vec<&str> = s.splitn(3, '-').collect();
        if parts.len() == 2 {
            // YYYY-MM → full month
            let year: i64 = parts[0].parse().ok()?;
            let month: i64 = parts[1].parse().ok()?;
            let start = month_to_epoch(year, month)?;
            let (ny, nm) = if month == 12 { (year + 1, 1) } else { (year, month + 1) };
            let end = month_to_epoch(ny, nm)? - 1;
            return Some((start, end));
        }
    }

    // Everything else: fall back to single day
    let start = parse_date_start(date_str)?;
    Some((start, start + 86_400 - 1))
}

/// Parse a date expression into a start epoch for `after:` / `before:` operators.
/// Supports: YYYY, YYYY-MM, YYYY-MM-DD, MM/DD/YYYY, MM/YYYY, today, yesterday,
/// last-week, last-month.
pub fn parse_date_start(date_str: &str) -> Option<i64> {
    let s = date_str.trim().to_lowercase();

    // Relative keywords
    let today_start = now_epoch() - (now_epoch() % 86_400);
    match s.as_str() {
        "today"      => return Some(today_start),
        "yesterday"  => return Some(today_start - 86_400),
        "last-week"  => return Some(today_start - 7 * 86_400),
        "last-month" => return Some(today_start - 30 * 86_400),
        _ => {}
    }

    // Year only: 2022
    if s.len() == 4 && s.chars().all(|c| c.is_ascii_digit()) {
        let year: i64 = s.parse().ok()?;
        return year_to_epoch(year);
    }

    if s.contains('-') {
        let parts: Vec<&str> = s.splitn(3, '-').collect();
        return match parts.len() {
            2 => month_to_epoch(parts[0].parse().ok()?, parts[1].parse().ok()?),
            3 => day_to_epoch(parts[0].parse().ok()?, parts[1].parse().ok()?, parts[2].parse().ok()?),
            _ => None,
        };
    }

    if s.contains('/') {
        let parts: Vec<&str> = s.split('/').collect();
        return match parts.len() {
            // MM/YYYY
            2 => month_to_epoch(parts[1].parse().ok()?, parts[0].parse().ok()?),
            // MM/DD/YYYY
            3 => day_to_epoch(parts[2].parse().ok()?, parts[0].parse().ok()?, parts[1].parse().ok()?),
            _ => None,
        };
    }

    None
}
