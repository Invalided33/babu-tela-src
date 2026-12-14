//! How long the messages of a conversation last when they disappear, as
//! Telegram offers it: a day, a week or a month, or any time from a minute
//! to a year (the server takes the same: worker routes.rs `set_ttl`).

use crate::{t, tf};

/// The shortest and the longest time (s).
pub const MIN: i64 = 60;
pub const MAX: i64 = 365 * 86_400;

/// The choices offered first: off, a day, a week, a month.
pub const PRESETS: [i64; 4] = [0, 86_400, 7 * 86_400, 30 * 86_400];

/// The units a time is given in, smallest first (s). A month is 30 days and
/// a year 365, as Telegram counts them.
pub const UNITS: [i64; 6] = [60, 3_600, 86_400, 7 * 86_400, 30 * 86_400, 365 * 86_400];

/// The unit's name, for the picker.
pub fn unit_name(unit: usize) -> &'static str {
    match unit {
        0 => t!("ttl.unit_minutes"),
        1 => t!("ttl.unit_hours"),
        2 => t!("ttl.unit_days"),
        3 => t!("ttl.unit_weeks"),
        4 => t!("ttl.unit_months"),
        _ => t!("ttl.unit_years"),
    }
}

/// `ttl` as an amount of the largest unit it is a whole number of.
pub fn split(ttl: i64) -> (i64, usize) {
    UNITS
        .iter()
        .enumerate()
        .rev()
        .find(|(_, u)| ttl >= **u && ttl % **u == 0)
        .map_or((ttl.max(1) / 60, 0), |(i, u)| (ttl / u, i))
}

/// The time a picker shows (`amount` of `unit`), if it is one there may be.
pub fn of(amount: &str, unit: usize) -> Option<i64> {
    let n: i64 = amount.trim().parse().ok()?;
    let secs = n.checked_mul(*UNITS.get(unit)?)?;
    (MIN..=MAX).contains(&secs).then_some(secs)
}

/// "5 minutos", "1 hora", "2 semanas", "1 mês", "1 ano".
pub fn text(ttl: i64) -> String {
    let (n, unit) = split(ttl);
    let one = n == 1;
    match (unit, one) {
        (0, true) => tf!("ttl.minute", n = n),
        (0, false) => tf!("ttl.minutes", n = n),
        (1, true) => tf!("ttl.hour", n = n),
        (1, false) => tf!("ttl.hours", n = n),
        (2, true) => tf!("ttl.day", n = n),
        (2, false) => tf!("ttl.days", n = n),
        (3, true) => tf!("ttl.week", n = n),
        (3, false) => tf!("ttl.weeks", n = n),
        (4, true) => tf!("ttl.month", n = n),
        (4, false) => tf!("ttl.months", n = n),
        (_, true) => tf!("ttl.year", n = n),
        (_, false) => tf!("ttl.years", n = n),
    }
}
