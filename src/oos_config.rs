#[derive(Clone, Copy, Debug, PartialEq)]
pub struct OosBrightnessTable {
    pub min_level: i32,
    pub max_level: i32,
    pub min_float: f32,
}

fn extract_int_attr(tag: &str, attr: &str) -> Option<i32> {
    let needle = format!("{}=\"", attr);
    let start = tag.find(&needle)? + needle.len();
    let end = tag[start..].find('"')? + start;
    tag[start..end].trim().parse::<i32>().ok()
}

pub fn parse_oos_brightness_xml(xml: &str) -> Option<OosBrightnessTable> {
    let table_start = xml.find("<brightness_table")?;
    let tag_end = xml[table_start..].find('>')? + table_start;
    let header = &xml[table_start..tag_end];

    let min_level = extract_int_attr(header, "min")?;
    let max_level = extract_int_attr(header, "max")?;
    if min_level <= 0 || max_level <= min_level {
        return None;
    }

    let mut min_backlight: Option<f32> = None;
    let mut total_max_backlight: f32 = 0.0;
    let mut rest = &xml[tag_end + 1..];

    while let Some(open_rel) = rest.find("<level>") {
        let content_start = open_rel + "<level>".len();
        let Some(close_rel) = rest[content_start..].find("</level>") else {
            break;
        };
        let row = &rest[content_start..content_start + close_rel];
        rest = &rest[content_start + close_rel + "</level>".len()..];

        let mut cols = row.split(',');
        let level_idx = cols.next().and_then(|s| s.trim().parse::<i32>().ok());
        let backlight = cols.next().and_then(|s| s.trim().parse::<f32>().ok());
        if let (Some(idx), Some(bl)) = (level_idx, backlight) {
            if bl > total_max_backlight {
                total_max_backlight = bl;
            }
            if min_backlight.is_none() && idx >= min_level && bl > 0.0 {
                min_backlight = Some(bl);
            }
        }
    }

    if total_max_backlight <= 0.0 {
        return None;
    }
    let min_bl = min_backlight?;
    let min_float = (min_bl / total_max_backlight).clamp(0.0, 0.45);

    Some(OosBrightnessTable {
        min_level,
        max_level,
        min_float,
    })
}

pub fn detect_vendor_oos_table() -> Option<OosBrightnessTable> {
    #[cfg(not(target_os = "android"))]
    {
        None
    }
    #[cfg(target_os = "android")]
    {
        // Only vendor-labeled config dirs are readable from a vendor HAL without AVC denials.
        for dir in ["/odm/etc", "/vendor/etc"] {
            let Ok(entries) = std::fs::read_dir(dir) else {
                continue;
            };
            let candidates: Vec<_> = entries
                .flatten()
                .map(|e| e.path())
                .filter(|p| {
                    p.file_name()
                        .and_then(|n| n.to_str())
                        .map(|name| {
                            name.starts_with("display_brightness_config")
                                && name.ends_with(".xml")
                                && !name.contains("common")
                                && !name.contains("app_list")
                        })
                        .unwrap_or(false)
                })
                .collect();
            if candidates.len() == 1 {
                if let Ok(xml) = std::fs::read_to_string(&candidates[0]) {
                    if let Some(parsed) = parse_oos_brightness_xml(&xml) {
                        return Some(parsed);
                    }
                }
            }
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_oos_table_and_computes_min_float() {
        let xml = r#"
            <root>
                <brightness_table max="8191" min="222">
                    <level>0, 0, 0.0, 1.0</level>
                    <level>222, 300, 2.5, 1.0</level>
                    <level>8191, 2048, 800.0, 1.0</level>
                    <level>10239, 4095, 1000.0, 1.0</level>
                </brightness_table>
            </root>
        "#;
        let table = parse_oos_brightness_xml(xml).expect("valid xml");
        assert_eq!(table.min_level, 222);
        assert_eq!(table.max_level, 8191);
        assert!((table.min_float - (300.0 / 4095.0)).abs() < 1e-6);
    }

    #[test]
    fn rejects_invalid_table_bounds() {
        let xml = r#"<brightness_table max="100" min="100"><level>100, 10</level></brightness_table>"#;
        assert_eq!(parse_oos_brightness_xml(xml), None);
    }
}
