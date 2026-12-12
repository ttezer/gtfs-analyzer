use gtfs_core::EntityType;

use super::common::{
    build_row_map, get_lexical_field, get_trimmed_field, looks_like_bcp47, looks_like_email,
    looks_like_url, make_k2_notice, parse_service_date, whitespace_only_format_failure,
    whitespace_trimmed_service_date, RowMap, shared_columns,
};
use crate::k1_parse::RawFile;

#[derive(Debug, Clone)]
pub struct FeedInfoRecord {
    pub feed_publisher_name: String,
    pub feed_publisher_url: String,
    pub feed_lang: String,
    pub feed_start_date: Option<(u32, u32, u32)>,
    pub feed_end_date: Option<(u32, u32, u32)>,
    pub feed_version: Option<String>,
    pub feed_contact_email: Option<String>,
    pub feed_contact_url: Option<String>,
    pub row: RowMap,
    pub line: u64,
}

pub fn validate_feed_info(file: &RawFile) -> (Vec<FeedInfoRecord>, Vec<gtfs_core::Notice>) {
    let mut notices = Vec::new();
    let mut records = Vec::new();
    let mut counter = 0;

    let columns = shared_columns(&file.headers);
    for (row_idx, row) in file.rows.iter().enumerate() {
        let line = file.line_of(row_idx);
        let row_map = build_row_map(&columns, row);

        let publisher_name = get_trimmed_field(&row_map, "feed_publisher_name")
            .unwrap_or("")
            .to_string();
        // if the column is absent from the header, ARC_025 takes over → skip
        if get_trimmed_field(&row_map, "feed_publisher_name") == Some("") {
            notices.push(make_k2_notice(
                &mut counter,
                "FIN_001",
                EntityType::Feed,
                None,
                Some(&row_map),
                &file.name,
                Some(line),
                Some("feed_publisher_name"),
                Some(String::new()),
                None,
                "feed_publisher_name is required.".to_string(),
                "Fill in the feed_publisher_name field.",
            ));
        }

        let publisher_url = get_lexical_field(&row_map, "feed_publisher_url")
            .unwrap_or("")
            .to_string();
        if publisher_url.is_empty() || !looks_like_url(&publisher_url) {
            notices.push(make_k2_notice(
                &mut counter,
                "FIN_002",
                EntityType::Feed,
                None,
                Some(&row_map),
                &file.name,
                Some(line),
                Some("feed_publisher_url"),
                Some(publisher_url.clone()),
                None,
                super::common::K2Message::parse_failure("feed_publisher_url is missing or invalid.".to_string()),
                "Enter a valid http/https URL for feed_publisher_url.",
            ));
        }

        let feed_lang = get_lexical_field(&row_map, "feed_lang")
            .unwrap_or("")
            .to_string();
        if feed_lang.is_empty() || !looks_like_bcp47(&feed_lang) {
            notices.push(make_k2_notice(
                &mut counter,
                "FIN_003",
                EntityType::Feed,
                None,
                Some(&row_map),
                &file.name,
                Some(line),
                Some("feed_lang"),
                Some(feed_lang.clone()),
                None,
                super::common::K2Message::parse_failure("feed_lang is missing or invalid.".to_string()),
                "Enter a valid IETF BCP 47 language tag for feed_lang.",
            ));
        }

        let default_lang = get_lexical_field(&row_map, "default_lang")
            .filter(|v| !v.is_empty())
            .map(str::to_string);
        if let Some(ref lang) = default_lang {
            if !looks_like_bcp47(lang) {
                let mut n = make_k2_notice(
                    &mut counter,
                    "FIN_004",
                    EntityType::Feed,
                    None,
                    Some(&row_map),
                    &file.name,
                    Some(line),
                    Some("default_lang"),
                    Some(lang.clone()),
                    None,
                    "default_lang is not a valid BCP 47 language tag.".to_string(),
                    "Enter a valid IETF BCP 47 language tag for default_lang.",
                );
                if whitespace_only_format_failure(lang, looks_like_bcp47) {
                    n.whitespace_derived = true;
                }
                notices.push(n);
            }
        }

        let feed_start_date = parse_date_field(
            &row_map,
            &mut notices,
            &mut counter,
            "FIN_005",
            "feed_start_date",
            line,
            &file.name,
        );
        let feed_end_date = parse_date_field(
            &row_map,
            &mut notices,
            &mut counter,
            "FIN_006",
            "feed_end_date",
            line,
            &file.name,
        );

        // FIN_014: feed_start_date or feed_end_date is missing (missing_feed_info_date)
        let raw_start = get_trimmed_field(&row_map, "feed_start_date")
            .unwrap_or("")
            .to_string();
        let raw_end = get_trimmed_field(&row_map, "feed_end_date")
            .unwrap_or("")
            .to_string();
        if raw_start.is_empty() || raw_end.is_empty() {
            notices.push(make_k2_notice(
                &mut counter, "FIN_014", EntityType::Feed, None,
                Some(&row_map), &file.name, Some(line), None,
                None, None,
                "feed_start_date and/or feed_end_date is missing; the feed validity period cannot be determined.".to_string(),
                "Fill in feed_start_date and feed_end_date in YYYYMMDD format.",
            ));
        }
        if let (Some(start), Some(end)) = (feed_start_date, feed_end_date) {
            if end < start {
                notices.push(make_k2_notice(
                    &mut counter,
                    "FIN_012",
                    EntityType::Feed,
                    None,
                    Some(&row_map),
                    &file.name,
                    Some(line),
                    Some("feed_start_date"),
                    Some(format!("{}-{:02}-{:02}", start.0, start.1, start.2)),
                    Some(format!("≤ {}-{:02}-{:02}", end.0, end.1, end.2)),
                    format!("feed_start_date ({}-{:02}-{:02}) feed_end_date ({}-{:02}-{:02})'den sonra.",
                        start.0, start.1, start.2, end.0, end.1, end.2),
                    "Set feed_start_date to be equal to or before feed_end_date.",
                ));
            }
        }

        let feed_version = get_trimmed_field(&row_map, "feed_version")
            .filter(|v| !v.is_empty())
            .map(str::to_string);
        if feed_version.is_none() {
            notices.push(make_k2_notice(
                &mut counter,
                "FIN_007",
                EntityType::Feed,
                None,
                Some(&row_map),
                &file.name,
                Some(line),
                Some("feed_version"),
                Some(String::new()),
                None,
                "feed_version is recommended but missing.".to_string(),
                "Fill in feed_version for version tracking.",
            ));
        }

        let feed_contact_email = get_lexical_field(&row_map, "feed_contact_email")
            .filter(|v| !v.is_empty())
            .map(str::to_string);
        if let Some(email) = feed_contact_email.as_deref() {
            if !looks_like_email(email) {
                notices.push(make_k2_notice(
                    &mut counter,
                    "FIN_008",
                    EntityType::Feed,
                    None,
                    Some(&row_map),
                    &file.name,
                    Some(line),
                    Some("feed_contact_email"),
                    Some(email.to_string()),
                    None,
                    "feed_contact_email is not a valid email address.".to_string(),
                    "Use a valid e-mail address for feed_contact_email, with no leading or trailing spaces.",
                ));
            }
        }

        let feed_contact_url = get_lexical_field(&row_map, "feed_contact_url")
            .filter(|v| !v.is_empty())
            .map(str::to_string);
        if let Some(url) = feed_contact_url.as_deref() {
            if !looks_like_url(url) {
                notices.push(make_k2_notice(
                    &mut counter,
                    "FIN_009",
                    EntityType::Feed,
                    None,
                    Some(&row_map),
                    &file.name,
                    Some(line),
                    Some("feed_contact_url"),
                    Some(url.to_string()),
                    None,
                    "feed_contact_url is not a valid URL.".to_string(),
                    "Use a valid http/https URL for feed_contact_url.",
                ));
            }
        }

        records.push(FeedInfoRecord {
            feed_publisher_name: publisher_name,
            feed_publisher_url: publisher_url,
            feed_lang,
            feed_start_date,
            feed_end_date,
            feed_version,
            feed_contact_email,
            feed_contact_url,
            row: row_map,
            line,
        });
    }

    // FIN_015: multiple feed_info records (more_than_one_entity)
    if records.len() > 1 {
        notices.push(make_k2_notice(
            &mut counter,
            "FIN_015",
            EntityType::Feed,
            None,
            None,
            &file.name,
            None,
            None,
            Some(records.len().to_string()),
            Some("1".to_string()),
            format!(
                "feed_info.txt has {} records; it must have exactly 1 row.",
                records.len()
            ),
            "Keep only one record in feed_info.txt.",
        ));
    }

    (records, notices)
}

fn parse_date_field(
    row_map: &RowMap,
    notices: &mut Vec<gtfs_core::Notice>,
    counter: &mut u32,
    rule_id: &str,
    field: &str,
    line: u64,
    file_name: &str,
) -> Option<(u32, u32, u32)> {
    match parse_service_date(row_map, field) {
        Ok(value) => value,
        Err(err) => {
            notices.push(make_k2_notice(
                counter,
                rule_id,
                EntityType::Feed,
                None,
                Some(row_map),
                file_name,
                Some(line),
                Some(field),
                get_trimmed_field(row_map, field).map(str::to_string),
                Some("YYYYMMDD".to_string()),
                err,
                "Set the field to a valid GTFS service date format (YYYYMMDD).",
            ));
            // Same decision as calendar: the rule used the raw value, while the validity window
            // carries the trimmed date. Otherwise `" 20260301"` would suppress CAL_014 (mdb-3155).
            whitespace_trimmed_service_date(row_map, field)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use smol_str::SmolStr;

    fn feed_info(row: Vec<&str>) -> RawFile {
        RawFile {
            name: "feed_info.txt".to_string(),
            headers: ["feed_publisher_name", "feed_publisher_url", "feed_lang"]
                .iter()
                .map(|s| (*s).to_string())
                .collect(),
            rows: vec![row.into_iter().map(SmolStr::from).collect()],
            bytes: 0,
            raw_text: None,
            zip_entry_name: None,
            skipped: Default::default(),
        }
    }

    /// The whitespace gate must not depend on the message language (issue #201): a valid URL or
    /// language tag padded with spaces is still marked as whitespace-derived.
    #[test]
    fn padded_publisher_url_and_feed_lang_are_whitespace_derived() {
        let (_, notices) =
            validate_feed_info(&feed_info(vec!["P", " https://example.org ", " en "]));
        for rule in ["FIN_002", "FIN_003"] {
            let found: Vec<_> = notices.iter().filter(|n| n.rule_id == rule).collect();
            assert_eq!(found.len(), 1, "{rule}: {notices:?}");
            assert!(found[0].whitespace_derived, "{rule} must be whitespace-derived");
        }
    }
}
