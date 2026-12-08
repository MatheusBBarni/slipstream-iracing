//! Manufacturer text badges. Slipstream ships no logos (PRD "Third-party
//! marks"): a car's make appears as a short text badge such as `MZD`.

const BADGES: &[(&str, &str)] = &[
    ("mazda", "MZD"),
    ("mx-5", "MZD"),
    ("mx5", "MZD"),
    ("bmw", "BMW"),
    ("porsche", "POR"),
    ("ferrari", "FER"),
    ("mercedes", "MER"),
    ("amg", "MER"),
    ("audi", "AUD"),
    ("ford", "FRD"),
    ("mustang", "FRD"),
    ("chevrolet", "CHV"),
    ("corvette", "CHV"),
    ("camaro", "CHV"),
    ("toyota", "TOY"),
    ("gr86", "TOY"),
    ("supra", "TOY"),
    ("lamborghini", "LAM"),
    ("mclaren", "MCL"),
    ("aston", "AST"),
    ("acura", "ACU"),
    ("cadillac", "CAD"),
    ("dallara", "DAL"),
    ("ligier", "LIG"),
    ("radical", "RAD"),
    ("honda", "HON"),
    ("hyundai", "HYU"),
    ("lotus", "LOT"),
    ("nissan", "NIS"),
    ("renault", "REN"),
    ("volkswagen", "VW"),
    ("vw ", "VW"),
    ("williams", "WIL"),
    ("lexus", "LEX"),
    ("subaru", "SUB"),
    ("pontiac", "PON"),
    ("kia", "KIA"),
    ("skip barber", "SKB"),
    ("ray ", "RAY"),
    ("formula vee", "VEE"),
    ("super formula", "SF"),
    ("indycar", "IND"),
    ("dallara ir", "DAL"),
    ("oreca", "ORE"),
    ("riley", "RIL"),
    ("holden", "HOL"),
    ("legends", "LEG"),
    ("pace car", "PACE"),
];

/// Short text badge for a car, from its screen name (or path).
pub fn badge(car_screen_name: &str, car_path: &str) -> String {
    let haystack = format!(
        "{} {} ",
        car_screen_name.to_lowercase(),
        car_path.to_lowercase()
    );
    if let Some((_, badge)) = BADGES.iter().find(|(needle, _)| haystack.contains(needle)) {
        return (*badge).to_owned();
    }
    car_screen_name
        .split_whitespace()
        .next()
        .map(|w| {
            w.chars()
                .filter(|c| c.is_ascii_alphanumeric())
                .take(3)
                .collect::<String>()
                .to_uppercase()
        })
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "---".to_owned())
}

#[cfg(test)]
mod tests {
    use super::badge;

    #[test]
    fn known_and_fallback() {
        assert_eq!(badge("Global Mazda MX-5 Cup", "mx5 mx52016"), "MZD");
        assert_eq!(badge("Porsche 911 GT3 R", "porsche992rgt3"), "POR");
        assert_eq!(badge("Zebra Sprint", "zebra"), "ZEB");
        assert_eq!(badge("", ""), "---");
    }
}
