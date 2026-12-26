//! Whether the colours of `theme.json` can be told from what is behind them.

fn light(color: &str) -> f64 {
    let part = |at: usize| {
        let value = u8::from_str_radix(&color[at..at + 2], 16).unwrap();
        let value = f64::from(value) / 255.;
        match value <= 0.03928 {
            true => value / 12.92,
            false => ((value + 0.055) / 1.055).powf(2.4),
        }
    };
    0.2126 * part(1) + 0.7152 * part(3) + 0.0722 * part(5)
}

fn contrast(one: &str, other: &str) -> f64 {
    let (one, other) = (light(one), light(other));
    (one.max(other) + 0.05) / (one.min(other) + 0.05)
}

#[test]
fn all_colours_can_be_seen() {
    let file: serde_json::Value = serde_json::from_str(include_str!("theme.json")).unwrap();
    for theme in file["themes"].as_array().unwrap() {
        let color = |name: &str| theme["colors"][name].as_str().unwrap();
        let least = |name: &str, behind: &str, least: f64| {
            let is = contrast(color(name), color(behind));
            assert!(
                is >= least,
                "{name} on {behind}: {is:.2}, less than {least}"
            );
        };
        for text in ["foreground", "muted.foreground", "warning.foreground"] {
            least(text, "background", 4.5);
        }
        least("info.foreground", "background", 4.5);
        least("primary.foreground", "primary.background", 4.5);
        least("input.border", "background", 3.);
        least("switch.background", "background", 3.);
    }
}
