//! Times as people say them.

/// How long ago, in the words that people use. `now` and `time` are seconds
/// since 1970.
pub fn ago(time: i64, now: i64) -> String {
    let seconds = now - time;
    let count = |n: i64, unit: &str| match n {
        1 => format!("1 {unit} ago"),
        n => format!("{n} {unit}s ago"),
    };
    match seconds {
        ..60 => "Just now".into(),
        60..3_600 => count(seconds / 60, "minute"),
        3_600..86_400 => count(seconds / 3_600, "hour"),
        86_400..172_800 => "Yesterday".into(),
        172_800..604_800 => count(seconds / 86_400, "day"),
        _ => date(time),
    }
}

/// Such as `3 Mar 2026`, in the time of Greenwich.
fn date(time: i64) -> String {
    const MONTHS: [&str; 12] = [
        "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
    ];
    // Years that begin in March have the odd day of leap years at their end.
    let days = time.div_euclid(86_400) + 719_468;
    let era = days.div_euclid(146_097);
    let day = days.rem_euclid(146_097);
    let year = (day - day / 1_460 + day / 36_524 - day / 146_096) / 365;
    let rest = day - (365 * year + year / 4 - year / 100);
    let month = (5 * rest + 2) / 153;
    let day = rest - (153 * month + 2) / 5 + 1;
    let index = (month + 2) % 12;
    let year = year + era * 400 + i64::from(index < 2);
    format!("{day} {} {year}", MONTHS[index as usize])
}

pub fn now() -> i64 {
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH);
    now.map_or(0, |time| time.as_secs() as i64)
}

#[cfg(test)]
mod tests {
    use super::{ago, date};

    #[test]
    fn times_are_told_in_words() {
        let now = 1_772_496_000;
        assert_eq!(date(now), "3 Mar 2026");
        assert_eq!(date(0), "1 Jan 1970");
        assert_eq!(date(1_709_164_800), "29 Feb 2024");
        assert_eq!(date(1_735_689_599), "31 Dec 2024");
        assert_eq!(ago(now - 30, now), "Just now");
        assert_eq!(ago(now - 60, now), "1 minute ago");
        assert_eq!(ago(now - 7_300, now), "2 hours ago");
        assert_eq!(ago(now - 90_000, now), "Yesterday");
        assert_eq!(ago(now - 864_000, now), "21 Feb 2026");
    }
}
