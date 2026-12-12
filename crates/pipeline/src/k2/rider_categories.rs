use gtfs_core::EntityType;

use super::common::{
    add_row_fields, build_row_map, get_lexical_field, get_raw_field, get_trimmed_field,
    looks_like_url, make_k2_notice, parse_u32, validate_enum, RowMap, shared_columns,
};
use crate::k1_parse::RawFile;

#[derive(Debug, Clone)]
pub struct RiderCategoryRecord {
    pub rider_category_id: String,
    pub rider_category_name: String,
    pub is_default_fare_category: Option<u32>,
    pub min_age: Option<u32>,
    pub max_age: Option<u32>,
    /// The spec field name is `eligibility_url`. (Until 2026-08-01 the parser
    /// read `rider_category_eligibility_url` — the spec has NO such field, so every
    /// valid value silently disappeared.)
    pub eligibility_url: Option<String>,
    pub row: RowMap,
    pub line: u64,
}

/// Planner context for rider category findings (K2, K3 and K4): the category as written.
pub const RIDER_CATEGORY_FIELDS: &[&str] = &[
    "rider_category_id",
    "rider_category_name",
    "min_age",
    "max_age",
    "is_default_fare_category",
];

pub fn validate_rider_categories(
    file: &RawFile,
) -> (Vec<RiderCategoryRecord>, Vec<gtfs_core::Notice>) {
    let mut notices = Vec::new();
    let mut records = Vec::new();
    let mut counter = 0;

    let columns = shared_columns(&file.headers);
    for (row_idx, row) in file.rows.iter().enumerate() {
        let line = file.line_of(row_idx);
        let row_map = build_row_map(&columns, row);
        let first_notice = notices.len();
        let id = get_raw_field(&row_map, "rider_category_id")
            .unwrap_or("")
            .to_string();
        let entity_id = (!id.is_empty()).then_some(id.clone());

        let name = get_trimmed_field(&row_map, "rider_category_name")
            .unwrap_or("")
            .to_string();
        // if the column is absent from the header, ARC_025 takes over → skip
        if get_trimmed_field(&row_map, "rider_category_name") == Some("") {
            notices.push(make_k2_notice(
                &mut counter,
                "RCT_002",
                EntityType::Row,
                entity_id.clone(),
                Some(&row_map),
                &file.name,
                Some(line),
                Some("rider_category_name"),
                None,
                Some("non-empty".to_string()),
                "rider_category_name is required.".to_string(),
                "Provide a name for each rider category.",
            ));
        }

        let is_default = match parse_u32(&row_map, "is_default_fare_category") {
            Ok(value) => {
                if let Some(v) = value {
                    if !validate_enum(&v.to_string(), &["0", "1"]) {
                        notices.push(make_k2_notice(
                            &mut counter,
                            "RCT_003",
                            EntityType::Row,
                            entity_id.clone(),
                            Some(&row_map),
                            &file.name,
                            Some(line),
                            Some("is_default_fare_category"),
                            Some(v.to_string()),
                            Some("0 or 1".to_string()),
                            "is_default_fare_category is not a valid enum value.".to_string(),
                            "Use 0 (not the default) or 1 (default).",
                        ));
                    }
                }
                value
            }
            Err(err) => {
                notices.push(make_k2_notice(
                    &mut counter,
                    "RCT_003",
                    EntityType::Row,
                    entity_id.clone(),
                    Some(&row_map),
                    &file.name,
                    Some(line),
                    Some("is_default_fare_category"),
                    get_trimmed_field(&row_map, "is_default_fare_category").map(str::to_string),
                    Some("0 or 1".to_string()),
                    err,
                    "Use 0 or 1.",
                ));
                None
            }
        };

        let min_age = match parse_u32(&row_map, "min_age") {
            Ok(v) => v,
            Err(err) => {
                notices.push(make_k2_notice(
                    &mut counter,
                    "RCT_004",
                    EntityType::Row,
                    entity_id.clone(),
                    Some(&row_map),
                    &file.name,
                    Some(line),
                    Some("min_age"),
                    get_trimmed_field(&row_map, "min_age").map(str::to_string),
                    Some(">= 0".to_string()),
                    err,
                    "Enter a non-negative integer for min_age.",
                ));
                None
            }
        };

        let max_age = match parse_u32(&row_map, "max_age") {
            Ok(v) => v,
            Err(err) => {
                notices.push(make_k2_notice(
                    &mut counter,
                    "RCT_004",
                    EntityType::Row,
                    entity_id.clone(),
                    Some(&row_map),
                    &file.name,
                    Some(line),
                    Some("max_age"),
                    get_trimmed_field(&row_map, "max_age").map(str::to_string),
                    Some(">= 0".to_string()),
                    err,
                    "Enter a non-negative integer for max_age.",
                ));
                None
            }
        };

        if let (Some(mn), Some(mx)) = (min_age, max_age) {
            if mx < mn {
                notices.push(make_k2_notice(
                    &mut counter,
                    "RCT_005",
                    EntityType::Row,
                    entity_id.clone(),
                    Some(&row_map),
                    &file.name,
                    Some(line),
                    Some("max_age"),
                    Some(mx.to_string()),
                    Some(format!(">= {mn}")),
                    format!("max_age ({mx}) cannot be less than min_age ({mn})."),
                    "Set max_age to be greater than or equal to min_age.",
                ));
            }
        }

        // RCT_007: spec type `URL` — same pattern as stop_url→STP_042 and route_url→RTS_005.
        let eligibility_url = get_lexical_field(&row_map, "eligibility_url")
            .filter(|v| !v.trim().is_empty())
            .map(str::to_string);
        if let Some(ref url) = eligibility_url {
            if !looks_like_url(url) {
                notices.push(make_k2_notice(
                    &mut counter,
                    "RCT_007",
                    EntityType::Row,
                    Some(id.clone()),
                    Some(&row_map),
                    &file.name,
                    Some(line),
                    Some("eligibility_url"),
                    Some(url.clone()),
                    None,
                    "eligibility_url is not a valid URL.".to_string(),
                    "Use a valid http/https URL for eligibility_url.",
                ));
            }
        }

        add_row_fields(
            &row_map,
            RIDER_CATEGORY_FIELDS,
            &mut notices[first_notice..],
        );
        records.push(RiderCategoryRecord {
            rider_category_id: id,
            rider_category_name: name,
            is_default_fare_category: is_default,
            min_age,
            max_age,
            eligibility_url,
            row: row_map,
            line,
        });
    }

    (records, notices)
}
