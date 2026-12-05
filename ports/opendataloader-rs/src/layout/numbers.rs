use crate::model::StyledSpan;

pub(crate) fn is_atomic_number(span: &StyledSpan) -> bool {
    is_formatted_number(&span.text)
        && span.text.chars().enumerate().all(|(i, c)| {
            !c.is_whitespace()
                || span
                    .symbol_width(i)
                    .is_none_or(|w| w <= span.font_size.0 * 0.9)
        })
}

/// A complete numeric token. Spaces may group thousands, but may not separate
/// arbitrary values. Keep the original spelling, sign and precision intact.
pub(crate) fn is_formatted_number(text: &str) -> bool {
    let mut text = text.trim();
    if let Some(inner) = text.strip_prefix('(').and_then(|s| s.strip_suffix(')')) {
        text = inner.trim();
    }
    text = text.trim_start_matches(['+', '-', '−']).trim();
    text = text.trim_start_matches(['€', '$', '£']).trim();
    text = text.trim_end_matches(['%', '€', '$', '£']).trim();
    let mut parts = text.split_whitespace();
    let Some(first) = parts.next() else {
        return false;
    };
    if !first.chars().any(|c| c.is_ascii_digit())
        || !first
            .chars()
            .all(|c| c.is_ascii_digit() || matches!(c, '.' | ','))
    {
        return false;
    }
    let mut grouped = false;
    let mut previous = first;
    for part in parts {
        // Only the last three-digit group may contain a decimal suffix.
        if previous.contains(['.', ','])
            || (!grouped && (first.len() > 3 || !first.bytes().all(|c| c.is_ascii_digit())))
        {
            return false;
        }
        let digits = part.bytes().take_while(u8::is_ascii_digit).count();
        if digits != 3 {
            return false;
        }
        let suffix = &part[digits..];
        let valid_suffix = suffix.is_empty()
            || (suffix.starts_with(['.', ','])
                && suffix.len() > 1
                && suffix[1..].bytes().all(|c| c.is_ascii_digit()));
        if !valid_suffix {
            return false;
        }
        grouped = true;
        previous = part;
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepts_localized_amounts_without_accepting_records() {
        for value in [
            "5 118,00",
            "2 354 672,00",
            "-1 234.56",
            "1.234,56",
            "(1 234,56)",
            "−1\u{202f}234,50 €",
        ] {
            assert!(is_formatted_number(value), "{value}");
        }
        for value in [
            "",
            "Amount 1 234",
            "12 34",
            "2024 2025",
            "1 234.56 789",
            "1 2 3",
        ] {
            assert!(!is_formatted_number(value), "{value}");
        }
    }
}
