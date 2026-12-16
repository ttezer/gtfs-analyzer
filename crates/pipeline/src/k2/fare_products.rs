use gtfs_core::EntityType;

use super::common::{
    add_row_fields, amount_has_iso4217_decimals, build_row_map, get_raw_field, get_trimmed_field,
    iso4217_minor_unit, make_k2_notice, parse_f64, RowMap, shared_columns,
};
use crate::k1_parse::RawFile;

#[derive(Debug, Clone)]
pub struct FareProductRecord {
    pub fare_product_id: String,
    pub fare_product_name: Option<String>,
    pub rider_category_id: Option<String>,
    pub fare_media_id: Option<String>,
    pub amount: Option<f64>,
    pub currency: String,
    pub row: RowMap,
    pub line: u64,
}

/// Planner context for fare product findings: the row as written.
pub const FARE_PRODUCT_FIELDS: &[&str] = &[
    "fare_product_id",
    "fare_product_name",
    "rider_category_id",
    "fare_media_id",
    "amount",
    "currency",
];

pub fn validate_fare_products(file: &RawFile) -> (Vec<FareProductRecord>, Vec<gtfs_core::Notice>) {
    let mut notices = Vec::new();
    let mut records = Vec::new();
    let mut counter = 0;
    // FPD_007: ONE summary per file — one feed produced 1.1M rows in the measurement.
    let mut iso_bad: u64 = 0;
    let mut iso_first: Option<(u64, String, String)> = None;

    // FPD_008: ONE summary per file (FPD_007 pattern); ARC_025 owns an absent column.
    let has_id_col = file.headers.iter().any(|h| h == "fare_product_id");
    let mut empty_id_rows: u64 = 0;
    let mut empty_id_lines: Vec<u64> = Vec::new();

    let columns = shared_columns(&file.headers);
    for (row_idx, row) in file.rows.iter().enumerate() {
        let line = file.line_of(row_idx);
        let row_map = build_row_map(&columns, row);
        let first_notice = notices.len();
        let id = get_raw_field(&row_map, "fare_product_id")
            .unwrap_or("")
            .to_string();
        let entity_id = (!id.is_empty()).then_some(id.clone());

        // FPD_008: fare_product_id is Required (MobilityData missing_required_field); a
        // whitespace-only value is empty too. Before this, only FLG_001 on a referencing
        // fare_leg_rules row showed the lost product.
        if has_id_col && id.trim().is_empty() {
            empty_id_rows += 1;
            if empty_id_lines.len() < super::fare_rules::EMPTY_ID_EXAMPLES {
                empty_id_lines.push(line);
            }
        }

        // FPD_007: the amount must use the currency's ISO 4217 number of decimal places.
        {
            let a = get_trimmed_field(&row_map, "amount").unwrap_or("");
            let c = get_trimmed_field(&row_map, "currency").unwrap_or("");
            if !amount_has_iso4217_decimals(a, c) {
                iso_bad += 1;
                if iso_first.is_none() {
                    iso_first = Some((line, a.to_string(), c.to_string()));
                }
            }
        }

        // NEGATIVE AMOUNTS ARE VALID — do not flag them. Spec (fare_products.amount):
        //   "May be negative to represent transfer discounts. May be zero to represent a
        //    fare product that is free."
        // Previously every negative value was flagged as Kritik·Spec by FPD_002; a valid feed
        // defining a transfer discount lost its publication score. FPD_002 now measures only
        // that the field is MISSING or NON-NUMERIC.
        let amount = match parse_f64(&row_map, "amount") {
            Ok(value) => {
                if value.is_none() && get_trimmed_field(&row_map, "amount") == Some("") {
                    notices.push(make_k2_notice(
                        &mut counter,
                        "FPD_002",
                        EntityType::Row,
                        entity_id.clone(),
                        Some(&row_map),
                        &file.name,
                        Some(line),
                        Some("amount"),
                        None,
                        Some("numeric value".to_string()),
                        "amount is required.".to_string(),
                        "Enter an amount for the fare product.",
                    ));
                }
                value
            }
            Err(err) => {
                notices.push(make_k2_notice(
                    &mut counter,
                    "FPD_002",
                    EntityType::Row,
                    entity_id.clone(),
                    Some(&row_map),
                    &file.name,
                    Some(line),
                    Some("amount"),
                    get_trimmed_field(&row_map, "amount").map(str::to_string),
                    None,
                    err,
                    "Enter a valid numeric value for amount.",
                ));
                None
            }
        };

        let currency = get_trimmed_field(&row_map, "currency")
            .unwrap_or("")
            .to_string();
        // ⚠️ ISO 4217 ACTIVE code list (issue #82): the old check was "three uppercase letters",
        // so `ZZZ` passed and `iso4217_minor_unit` silently treated it as two decimal places.
        if !super::common::is_iso4217(&currency) {
            notices.push(make_k2_notice(
                &mut counter,
                "FPD_003",
                EntityType::Row,
                entity_id.clone(),
                Some(&row_map),
                &file.name,
                Some(line),
                Some("currency"),
                Some(currency.clone()),
                Some("ISO 4217".to_string()),
                "currency is not a valid ISO 4217 code.".to_string(),
                "Use a 3-letter uppercase ISO 4217 currency code (e.g., TRY, EUR, USD).",
            ));
        }

        add_row_fields(&row_map, FARE_PRODUCT_FIELDS, &mut notices[first_notice..]);
        records.push(FareProductRecord {
            fare_product_id: id,
            fare_product_name: get_trimmed_field(&row_map, "fare_product_name")
                .filter(|v| !v.trim().is_empty())
                .map(str::to_string),
            rider_category_id: get_raw_field(&row_map, "rider_category_id")
                .filter(|v| !v.trim().is_empty())
                .map(str::to_string),
            fare_media_id: get_raw_field(&row_map, "fare_media_id")
                .filter(|v| !v.trim().is_empty())
                .map(str::to_string),
            amount,
            currency,
            row: row_map,
            line,
        });
    }

    if let Some(&first) = empty_id_lines.first() {
        notices.push(make_k2_notice(
            &mut counter, "FPD_008", EntityType::File, None, None,
            &file.name, Some(first), Some("fare_product_id"),
            Some(empty_id_rows.to_string()), None,
            format!(
                "fare_products.txt has {} with an empty fare_product_id (first: line {first}); \
                 no fare leg can refer to them.",
                super::fare_rules::rows_phrase(empty_id_rows)
            ),
            "Give every fare product a fare_product_id, or remove the row.",
        ));
        if let Some(last) = notices.last_mut() {
            let d = last.details.get_or_insert_with(Default::default);
            d.insert("affected_rows".to_string(), empty_id_rows.to_string());
            d.insert(
                "example_lines".to_string(),
                empty_id_lines.iter().map(u64::to_string).collect::<Vec<_>>().join(", "),
            );
        }
    }

    // FPD_007: one summary per FILE (DQ_016/ARC_032 pattern). Per-row emission meant
    // 2 million notices in the measurement, with 99.7% coming from two feeds.
    if let Some((line, amount, currency)) = iso_first {
        // ⚠️ `None` = the code is not in the table or its decimal places are undefined;
        // the message must say this instead of inventing a "2 places" expectation.
        let minor_unit = iso4217_minor_unit(&currency);
        let want_value = minor_unit.map_or_else(|| "undefined".to_string(), |u| u.to_string());
        // An undefined minor unit is its own sentence, so the Turkish dictionary can say "tanımsız".
        let want = minor_unit.map_or_else(
            || "decimal places undefined".to_string(),
            |u| format!("{u} decimal places expected"),
        );
        notices.push(make_k2_notice(
            &mut counter, "FPD_007", EntityType::File, None, None,
            &file.name, Some(line), Some("amount"),
            Some(format!("{iso_bad} rows")), Some(format!("{want_value} decimal places")),
            format!(
                "fare_products.txt has {iso_bad} amounts without the ISO 4217 decimal places of their currency \
                 (e.g. line {line}: amount {amount} in {currency} — {want})."
            ),
            "Write amounts with the decimal places of their currency (for example 0.90 for EUR, 150 for JPY).",
        ));
        // Planner context: the first amount and currency as written.
        if let Some(last) = notices.last_mut() {
            let d = last.details.get_or_insert_with(Default::default);
            d.insert("example_amount".to_string(), amount.to_string());
            d.insert("example_currency".to_string(), currency.to_string());
        }
    }

    (records, notices)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn raw(rows: &[&str]) -> RawFile {
        RawFile {
            name: "fare_products.txt".to_string(),
            headers: vec!["fare_product_id".into(), "amount".into(), "currency".into()],
            rows: rows
                .iter()
                .map(|r| r.split(',').map(Into::into).collect())
                .collect(),
            ..Default::default()
        }
    }

    /// Spec: "amount … May be negative to represent transfer discounts."
    /// A valid feed defining a transfer discount must not receive a Kritik·Spec finding.
    #[test]
    fn negative_amount_is_valid_and_not_flagged() {
        let (recs, notices) = validate_fare_products(&raw(&["P1,-1.50,USD"]));
        assert!(
            !notices.iter().any(|n| n.rule_id == "FPD_002"),
            "negatif tutar geçerlidir (aktarma indirimi) → FPD_002 çıkmamalı: {:?}",
            notices.iter().map(|n| &n.message).collect::<Vec<_>>()
        );
        assert_eq!(recs[0].amount, Some(-1.5), "değer kaydedilmeli");
    }

    #[test]
    fn zero_amount_is_valid() {
        let (_, notices) = validate_fare_products(&raw(&["P1,0,USD"]));
        assert!(
            !notices.iter().any(|n| n.rule_id == "FPD_002"),
            "sıfır tutar geçerlidir (ücretsiz ürün)"
        );
    }

    /// Narrowing the rule must not weaken it: missing and non-numeric amounts are STILL caught.
    #[test]
    fn missing_or_non_numeric_amount_still_flagged() {
        let (_, n1) = validate_fare_products(&raw(&["P1,,USD"]));
        assert!(
            n1.iter().any(|n| n.rule_id == "FPD_002"),
            "boş tutar FPD_002 üretmeli"
        );
        let (_, n2) = validate_fare_products(&raw(&["P1,abc,USD"]));
        assert!(
            n2.iter().any(|n| n.rule_id == "FPD_002"),
            "sayısal olmayan tutar FPD_002 üretmeli"
        );
    }

    /// fare_products.fare_product_id is Required; MobilityData reports an empty or
    /// whitespace-only value as missing_required_field. Before FPD_008 only a symptom showed:
    /// FLG_001 on the fare_leg_rules row that pointed at the lost product.
    #[test]
    fn fpd008_summarises_empty_and_whitespace_product_ids_once() {
        let (_, notices) = validate_fare_products(&raw(&[",1.00,USD", "P2,1.00,USD", " ,2.00,USD"]));
        let hits: Vec<_> = notices.iter().filter(|n| n.rule_id == "FPD_008").collect();
        assert_eq!(hits.len(), 1, "{hits:?}");
        assert_eq!(hits[0].line, Some(2));
        assert_eq!(hits[0].field.as_deref(), Some("fare_product_id"));
        let d = hits[0].details.as_ref().expect("details");
        assert_eq!(d.get("affected_rows").map(String::as_str), Some("2"));
        assert_eq!(d.get("example_lines").map(String::as_str), Some("2, 4"));
    }

    #[test]
    fn fpd008_is_silent_when_ids_are_filled_or_the_column_is_absent() {
        let (_, notices) = validate_fare_products(&raw(&["P1,1.00,USD"]));
        assert!(!notices.iter().any(|n| n.rule_id == "FPD_008"));
        let file = RawFile {
            name: "fare_products.txt".to_string(),
            headers: vec!["amount".into(), "currency".into()],
            rows: vec![vec!["1.00".into(), "USD".into()]],
            ..Default::default()
        };
        let (_, notices) = validate_fare_products(&file);
        assert!(!notices.iter().any(|n| n.rule_id == "FPD_008"));
    }
}
