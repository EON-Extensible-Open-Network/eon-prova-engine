// SPDX-License-Identifier: AGPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 EON contributors

//! The pieces of JavaScript the original leans on.

/// `\s` and what `String.prototype.trim` removes.
pub(crate) fn is_space(c: char) -> bool {
    c == '\u{feff}' || (c.is_whitespace() && c != '\u{85}')
}

/// `\w`.
pub(crate) fn is_word(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

pub(crate) fn trim_start(s: &str) -> &str {
    s.trim_start_matches(is_space)
}

pub(crate) fn trim(s: &str) -> &str {
    s.trim_matches(is_space)
}

/// `.replace(/[#;].*$/, '')`: `.` stops at a line terminator, so only a comment with none
/// after it is removed.
pub(crate) fn strip_comment(s: &str) -> &str {
    let from = s
        .char_indices()
        .rev()
        .find(|(_, c)| matches!(c, '\r' | '\u{2028}' | '\u{2029}'))
        .map_or(0, |(i, c)| i + c.len_utf8());
    match s[from..].find(['#', ';']) {
        Some(i) => &s[..from + i],
        None => s,
    }
}

/// `parseInt(s)`; `None` stands for `undefined`.
pub(crate) fn parse_int(s: Option<&str>) -> f64 {
    let Some(s) = s else { return f64::NAN };
    let s = trim_start(s);
    let (sign, s) = match s.strip_prefix('-') {
        Some(rest) => (-1.0, rest),
        None => (1.0, s.strip_prefix('+').unwrap_or(s)),
    };
    let (radix, s) = match s.strip_prefix("0x").or_else(|| s.strip_prefix("0X")) {
        Some(rest) => (16, rest),
        None => (10, s),
    };
    let mut digits = s.chars().map_while(|c| c.to_digit(radix)).peekable();
    if digits.peek().is_none() {
        return f64::NAN;
    }
    sign * digits.fold(0.0, |n, d| n * f64::from(radix) + f64::from(d))
}

/// The conversion JavaScript's bit operators apply to a number.
pub(crate) fn to_int32(n: f64) -> i32 {
    if !n.is_finite() {
        return 0;
    }
    (n.trunc().rem_euclid(4_294_967_296.0) as u32).cast_signed()
}
