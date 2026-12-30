//! ST's program brings a library of SEGGER of its own, which replaces older
//! firmware of a J-Link without a question. So both are compared before.

/// Such as `Jan 30 2023 11:28:07`, in an order that can be compared.
type Built = (u32, usize, u32, String);

const MONTHS: [&str; 12] = [
    "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
];

fn built(firmware: &str) -> Option<Built> {
    let (_, date) = firmware.split_once(" compiled ")?;
    let mut parts = date.split_whitespace();
    let month = parts.next()?;
    let month = MONTHS.iter().position(|name| *name == month)?;
    let day = parts.next()?.parse().ok()?;
    let year = parts.next()?.parse().ok()?;
    Some((year, month, day, parts.next().unwrap_or_default().into()))
}

/// What the user has to know before ST's program uses the probe. `own` is the
/// firmware of the probe, and `other` the one that the library has for it.
pub fn risk(own: &str, other: Option<&str>) -> Option<String> {
    let Some((own, other)) = built(own).zip(other.and_then(built)) else {
        return Some(
            "ST's program uses a library of SEGGER, which does not tell whether it has newer \
             firmware for this J-Link. If an update begins, do not pull the cable."
                .into(),
        );
    };
    let date = |(year, month, day, _): &Built| format!("{day} {} {year}", MONTHS[*month]);
    (other > own).then(|| {
        format!(
            "ST's program replaces the one of {} with that of {}. Do not pull the cable meanwhile.",
            date(&own),
            date(&other)
        )
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn asks_only_if_the_probe_could_get_other_firmware() {
        let own = "J-Link V10 compiled Jan 30 2023 11:28:07";
        let risk = |other: &str| risk(own, Some(other));
        assert_eq!(risk(own), None);
        assert_eq!(risk("J-Link V10 compiled Dec  2 2022 23:00:00"), None);
        for newer in [
            "J-Link V10 compiled Jan 30 2023 11:28:08",
            "J-Link V10 compiled Feb  1 2023 09:00:00",
            "J-Link V10 compiled Jan  1 2024 00:00:00",
        ] {
            assert!(risk(newer).unwrap().contains("30 Jan 2023"), "{newer}");
        }
    }

    #[test]
    fn what_cannot_be_compared_is_for_the_user_to_decide() {
        let own = "J-Link STLink V21 compiled Dec  2 2026 10:32:47";
        assert!(risk(own, None).unwrap().contains("does not tell"));
        assert!(risk(own, Some("")).is_some());
        assert!(risk("", Some(own)).is_some());
    }
}
