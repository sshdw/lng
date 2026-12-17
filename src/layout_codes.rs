pub struct LayoutIn {
    pub hkl_low: u32,
    pub lang: u16,
    pub iso639: Option<String>,
    pub iso3166: Option<String>,
}

pub struct LayoutLabel {
    pub hkl_low: u32,
    pub text: String,
}

pub fn assign_labels(items: &[LayoutIn]) -> Vec<LayoutLabel> {
    let bases: Vec<String> = items.iter().map(base_code).collect();
    let base_counts = counts_owned(&bases);

    let mut labels: Vec<String> = Vec::with_capacity(items.len());
    for (item, base) in items.iter().zip(bases.iter()) {
        if base_counts.get(base).copied().unwrap_or(0) < 2 {
            labels.push(base.clone());
            continue;
        }
        match country_code(item) {
            Some(country) => labels.push(format!("{base}-{country}")),
            None => labels.push(format!("{base}-{:08X}", item.hkl_low)),
        }
    }

    let with_country: Vec<bool> = items.iter().map(|item| country_code(item).is_some()).collect();
    let mid_counts = counts_owned(&labels);
    for ((label, item), had_country) in labels.iter_mut().zip(items.iter()).zip(with_country) {
        if !had_country || mid_counts.get(label).copied().unwrap_or(0) < 2 {
            continue;
        }
        label.push_str(&format!("-{:08X}", item.hkl_low));
    }

    let final_counts = counts_owned(&labels);
    let mut seen: std::collections::HashMap<String, usize> = std::collections::HashMap::new();
    for label in &mut labels {
        if final_counts.get(label).copied().unwrap_or(0) < 2 {
            continue;
        }
        let n = {
            let entry = seen.entry(label.clone()).or_insert(0);
            *entry += 1;
            *entry
        };
        if n >= 2 {
            label.push_str(&format!("-{n}"));
        }
    }

    items
        .iter()
        .zip(labels)
        .map(|(item, text)| LayoutLabel {
            hkl_low: item.hkl_low,
            text,
        })
        .collect()
}

pub fn click_target(clicked: usize, active: usize) -> Option<usize> {
    if clicked == active {
        None
    } else {
        Some(clicked)
    }
}

fn ascii_upper(raw: &str) -> String {
    raw.chars()
        .filter(|c| c.is_ascii())
        .map(|c| c.to_ascii_uppercase())
        .collect()
}

fn base_code(item: &LayoutIn) -> String {
    let code = item
        .iso639
        .as_deref()
        .map(ascii_upper)
        .unwrap_or_default();
    if code.is_empty() {
        format!("{:04X}", item.lang)
    } else if code == "KK" {
        "KZ".to_string()
    } else {
        code
    }
}

fn country_code(item: &LayoutIn) -> Option<String> {
    let code = ascii_upper(item.iso3166.as_deref()?);
    if code.is_empty() {
        None
    } else {
        Some(code)
    }
}

fn counts_owned(labels: &[String]) -> std::collections::HashMap<String, usize> {
    let mut map = std::collections::HashMap::new();
    for label in labels {
        *map.entry(label.clone()).or_insert(0) += 1;
    }
    map
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(hkl_low: u32, lang: u16, iso639: Option<&str>, iso3166: Option<&str>) -> LayoutIn {
        LayoutIn {
            hkl_low,
            lang,
            iso639: iso639.map(str::to_string),
            iso3166: iso3166.map(str::to_string),
        }
    }

    fn texts(items: &[LayoutIn]) -> Vec<String> {
        assign_labels(items).into_iter().map(|label| label.text).collect()
    }

    #[test]
    fn single_codes() {
        assert_eq!(texts(&[item(0x0419, 0x0419, Some("ru"), None)]), vec!["RU"]);
        assert_eq!(texts(&[item(0x043F, 0x043F, Some("kk"), None)]), vec!["KZ"]);
        assert_eq!(texts(&[item(0x0409, 0x0409, Some("en"), None)]), vec!["EN"]);
    }

    #[test]
    fn kk_and_upper_kk_both_become_kz() {
        assert_eq!(texts(&[item(0x043F, 0x043F, Some("kk"), None)]), vec!["KZ"]);
        assert_eq!(texts(&[item(0x043F, 0x043F, Some("KK"), None)]), vec!["KZ"]);
    }

    #[test]
    fn owner_trio_keeps_order_and_hkl() {
        let items = [
            item(0x0419, 0x0419, Some("ru"), Some("RU")),
            item(0x043F, 0x043F, Some("kk"), Some("KZ")),
            item(0x0409, 0x0409, Some("en"), Some("US")),
        ];
        let labels = assign_labels(&items);
        assert_eq!(
            labels
                .iter()
                .map(|label| label.text.as_str())
                .collect::<Vec<_>>(),
            vec!["RU", "KZ", "EN"]
        );
        assert_eq!(labels[0].hkl_low, 0x0419);
        assert_eq!(labels[1].hkl_low, 0x043F);
        assert_eq!(labels[2].hkl_low, 0x0409);
    }

    #[test]
    fn english_country_collision() {
        let items = [
            item(0x0409, 0x0409, Some("en"), Some("US")),
            item(0x0809, 0x0809, Some("en"), Some("GB")),
        ];
        assert_eq!(texts(&items), vec!["EN-US", "EN-GB"]);
    }

    #[test]
    fn single_en_does_not_gain_a_country() {
        assert_eq!(
            texts(&[item(0x0409, 0x0409, Some("en"), Some("US"))]),
            vec!["EN"]
        );
    }

    #[test]
    fn empty_iso639_uses_langid() {
        assert_eq!(texts(&[item(0x043F, 0x043F, None, None)]), vec!["043F"]);
        assert_eq!(texts(&[item(0x043F, 0x043F, Some(""), None)]), vec!["043F"]);
    }

    #[test]
    fn same_country_collision_appends_hkl() {
        let items = [
            item(0x00000409, 0x0409, Some("en"), Some("US")),
            item(0x00010409, 0x0409, Some("en"), Some("US")),
        ];
        assert_eq!(texts(&items), vec!["EN-US-00000409", "EN-US-00010409"]);
    }

    #[test]
    fn empty_country_collision_uses_hkl_digits() {
        let items = [
            item(0x00000409, 0x0409, Some("en"), None),
            item(0x00000809, 0x0809, Some("en"), Some("")),
        ];
        assert_eq!(texts(&items), vec!["EN-00000409", "EN-00000809"]);
    }

    #[test]
    fn still_colliding_labels_gain_numeric_suffixes() {
        let items = [
            item(0x00000409, 0x0409, Some("en"), Some("US")),
            item(0x00000409, 0x0409, Some("en"), Some("US")),
            item(0x00000409, 0x0409, Some("en"), Some("US")),
        ];
        assert_eq!(
            texts(&items),
            vec!["EN-US-00000409", "EN-US-00000409-2", "EN-US-00000409-3"]
        );
    }

    #[test]
    fn click_target_skips_the_active_index() {
        assert_eq!(click_target(0, 0), None);
        assert_eq!(click_target(1, 1), None);
        assert_eq!(click_target(0, 2), Some(0));
        assert_eq!(click_target(2, 0), Some(2));
    }
}
