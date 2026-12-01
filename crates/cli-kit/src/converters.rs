//! Reusable value converters, independent of any parser and of
//! presentation. The same converter should serve every source a value
//! can arrive from — argv, a prompt, an environment variable, a config
//! file — so a quantity means the same thing everywhere. Semantics mirror
//! the `cells.cli` converters (cli-kit's Python sister) exactly, so the
//! two ecosystems agree on what "1.5K" or "enabled" mean.

/// Tokens that mean true (matched case-insensitively, after trimming).
pub const TRUTHY_VALUES: &[&str] = &["1", "true", "yes", "on", "y", "t", "enabled"];
/// Tokens that mean false (matched case-insensitively, after trimming).
pub const FALSY_VALUES: &[&str] = &["0", "false", "no", "off", "n", "f", "disabled"];

/// Parse a boolean token strictly: unknown tokens are an error, so a
/// misspelled flag value fails loudly instead of reading as false.
pub fn parse_bool(value: &str) -> Result<bool, String> {
    let normalized = value.trim().to_ascii_lowercase();
    if TRUTHY_VALUES.contains(&normalized.as_str()) {
        return Ok(true);
    }
    if FALSY_VALUES.contains(&normalized.as_str()) {
        return Ok(false);
    }
    Err("expected a boolean (true/false, yes/no, on/off, 1/0)".to_string())
}

const DECIMAL_UNITS: &[(&str, u128)] = &[
    ("P", 1000u128.pow(5)),
    ("T", 1000u128.pow(4)),
    ("G", 1000u128.pow(3)),
    ("M", 1000u128.pow(2)),
    ("K", 1000),
];

fn unit_multiplier(suffix: &str) -> Option<u128> {
    if suffix.is_empty() {
        return Some(1);
    }
    let (letter, binary) = match suffix.strip_suffix('I') {
        Some(letter) => (letter, true),
        None => (suffix, false),
    };
    let position = "KMGTP".find(letter)? + 1;
    if letter.len() != 1 {
        return None;
    }
    Some(if binary {
        1024u128.pow(position as u32)
    } else {
        1000u128.pow(position as u32)
    })
}

/// Parse a human integer quantity: a decimal number with an optional
/// decimal (K/M/G/T/P, powers of 1000) or binary (Ki/Mi/Gi/Ti/Pi,
/// powers of 1024) suffix, e.g. "1.5K" = 1500, "2Mi" = 2097152.
/// Fractional results truncate toward zero. Arithmetic is exact integer
/// arithmetic, so large quantities lose nothing to float rounding.
pub fn parse_human_int(value: &str) -> Result<u64, String> {
    let text = value.trim();
    let split = text
        .find(|c: char| !(c.is_ascii_digit() || c == '.'))
        .unwrap_or(text.len());
    let (number, rest) = text.split_at(split);
    let suffix = rest.trim().to_ascii_uppercase();
    let multiplier =
        unit_multiplier(&suffix).ok_or_else(|| "invalid integer quantity".to_string())?;
    let (whole, fraction) = match number.split_once('.') {
        Some((whole, fraction)) => (whole, fraction),
        None => (number, ""),
    };
    if whole.is_empty() && fraction.is_empty() {
        return Err("invalid integer quantity".to_string());
    }
    if number.matches('.').count() > 1 {
        return Err("invalid integer quantity".to_string());
    }
    let digits = format!("{whole}{fraction}");
    let combined: u128 = digits
        .parse()
        .map_err(|_| "invalid integer quantity".to_string())?;
    let scaled = combined * multiplier / 10u128.pow(fraction.len() as u32);
    u64::try_from(scaled).map_err(|_| "integer quantity out of range".to_string())
}

/// Parse a human integer, returning `default` when the value is absent
/// or invalid — for configuration sources where a bad value should not
/// take the program down.
pub fn parse_human_int_or_default(value: Option<&str>, default: u64) -> u64 {
    match value {
        Some(value) => parse_human_int(value).unwrap_or(default),
        None => default,
    }
}

/// Format a quantity in human form: plain below 1000, otherwise the
/// largest decimal unit with at most one decimal (round-half-even).
/// Intentionally approximate — it is for display, not storage.
pub fn format_human_int(value: u64) -> String {
    if value < 1000 {
        return value.to_string();
    }
    for (suffix, unit) in DECIMAL_UNITS {
        let unit = *unit as u64;
        if value >= unit {
            if value.is_multiple_of(unit) {
                return format!("{}{suffix}", value / unit);
            }
            // One decimal, round-half-even, in exact integer arithmetic.
            let scaled = value as u128 * 10;
            let unit128 = unit as u128;
            let mut quotient = scaled / unit128;
            let remainder = scaled % unit128;
            match (remainder * 2).cmp(&unit128) {
                std::cmp::Ordering::Greater => quotient += 1,
                std::cmp::Ordering::Equal => {
                    if quotient % 2 == 1 {
                        quotient += 1;
                    }
                }
                std::cmp::Ordering::Less => {}
            }
            let whole = quotient / 10;
            let tenth = quotient % 10;
            if tenth == 0 {
                return format!("{whole}{suffix}");
            }
            return format!("{whole}.{tenth}{suffix}");
        }
    }
    value.to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bool_tokens_are_strict() {
        assert!(parse_bool("Yes").unwrap());
        assert!(parse_bool(" enabled ").unwrap());
        assert!(!parse_bool("off").unwrap());
        assert!(!parse_bool("0").unwrap());
        assert!(parse_bool("maybe").is_err());
        assert!(parse_bool("").is_err());
    }

    #[test]
    fn human_int_decimal_and_binary_units() {
        assert_eq!(parse_human_int("10").unwrap(), 10);
        assert_eq!(parse_human_int("1.5K").unwrap(), 1500);
        assert_eq!(parse_human_int("2Mi").unwrap(), 2 * 1024 * 1024);
        assert_eq!(parse_human_int("3g").unwrap(), 3_000_000_000);
        assert_eq!(parse_human_int("1.9").unwrap(), 1); // truncate toward zero
        assert_eq!(parse_human_int(" 4 K ").unwrap(), 4000);
        assert!(parse_human_int("").is_err());
        assert!(parse_human_int("K").is_err());
        assert!(parse_human_int("1.2.3").is_err());
        assert!(parse_human_int("-5").is_err());
        assert!(parse_human_int("5KB").is_err());
    }

    #[test]
    fn human_int_or_default_falls_back() {
        assert_eq!(parse_human_int_or_default(Some("2K"), 7), 2000);
        assert_eq!(parse_human_int_or_default(Some("junk"), 7), 7);
        assert_eq!(parse_human_int_or_default(None, 7), 7);
    }

    #[test]
    fn format_human_int_rounds_half_even_to_one_decimal() {
        assert_eq!(format_human_int(999), "999");
        assert_eq!(format_human_int(1000), "1K");
        assert_eq!(format_human_int(1500), "1.5K");
        assert_eq!(format_human_int(2_000_000), "2M");
        assert_eq!(format_human_int(1_250_000), "1.2M"); // 1.25 -> even down
        assert_eq!(format_human_int(1_350_000), "1.4M"); // 1.35 -> even up
        assert_eq!(format_human_int(1_200_000), "1.2M");
    }
}
