use gtfs_core::EntityType;

use super::common::make_k2_notice;
use crate::k1_parse::RawFile;

#[derive(Debug, Clone)]
pub struct FareRuleRecord {
    pub fare_id: String,
    pub route_id: Option<String>,
    pub origin_id: Option<String>,
    pub destination_id: Option<String>,
    pub contains_id: Option<String>,
    pub line: u64,
}

/// No `RowMap` is built per row: no consumer read it, and allocating a HashMap plus
/// header/value Strings for every row in large fare_rules files (mdb-992: 37 MB) made K2 take
/// 0.3 s natively versus 5.6 s (wasm32) / 25 s (wasm64) in WASM.
pub fn parse_fare_rules(file: &RawFile) -> Vec<FareRuleRecord> {
    // For a duplicate header, the old RowMap kept the last column; rposition gives the same result.
    let col = |name: &str| file.headers.iter().rposition(|h| h == name);
    let fare_id_col = col("fare_id");
    let route_id_col = col("route_id");
    let origin_id_col = col("origin_id");
    let destination_id_col = col("destination_id");
    let contains_id_col = col("contains_id");
    file.rows
        .iter()
        .enumerate()
        .map(|(row_idx, row)| {
            let raw = |c: Option<usize>| c.and_then(|i| row.get(i)).map(|v| v.as_str());
            let present = |c: Option<usize>| {
                raw(c)
                    .filter(|v| !v.trim().is_empty())
                    .map(str::to_string)
            };
            FareRuleRecord {
                fare_id: raw(fare_id_col).unwrap_or("").to_string(),
                route_id: present(route_id_col),
                origin_id: present(origin_id_col),
                destination_id: present(destination_id_col),
                contains_id: present(contains_id_col),
                line: file.line_of(row_idx),
            }
        })
        .collect()
}

/// Rows listed in an FRL_010 / FPD_008 summary.
pub(crate) const EMPTY_ID_EXAMPLES: usize = 5;

/// "1 row" / "N rows" for the FRL_010 / FPD_008 messages.
pub(crate) fn rows_phrase(n: u64) -> String {
    if n == 1 { "1 row".to_string() } else { format!("{n} rows") }
}

/// FRL_010: fare_rules.fare_id is Required (spec; MobilityData missing_required_field). An empty
/// or whitespace-only value attaches the rule to no fare, and the K4/K5 fare checks skip the row
/// silently. ONE summary per file: fare_rules has 1.1M rows in mdb-2837, and FRL_001 was folded
/// per distinct id for the same reason. Without the column ARC_025 reports the file → silent.
pub fn validate_fare_rules(file: &RawFile) -> Vec<gtfs_core::Notice> {
    let Some(col) = file.headers.iter().rposition(|h| h == "fare_id") else {
        return Vec::new();
    };
    let mut lines: Vec<u64> = Vec::new();
    let mut affected: u64 = 0;
    for (row_idx, row) in file.rows.iter().enumerate() {
        if row.get(col).map_or(true, |v| v.trim().is_empty()) {
            affected += 1;
            if lines.len() < EMPTY_ID_EXAMPLES {
                lines.push(file.line_of(row_idx));
            }
        }
    }
    let Some(&first) = lines.first() else {
        return Vec::new();
    };
    let mut counter = 0;
    let mut notice = make_k2_notice(
        &mut counter,
        "FRL_010",
        EntityType::File,
        None,
        None,
        &file.name,
        Some(first),
        Some("fare_id"),
        Some(affected.to_string()),
        None,
        format!(
            "fare_rules.txt has {} with an empty fare_id (first: line {first}); these rules apply to no fare.",
            rows_phrase(affected)
        ),
        "Fill in fare_id with a fare defined in fare_attributes.txt, or remove the row.",
    );
    let d = notice.details.get_or_insert_with(Default::default);
    d.insert("affected_rows".to_string(), affected.to_string());
    d.insert(
        "example_lines".to_string(),
        lines.iter().map(u64::to_string).collect::<Vec<_>>().join(", "),
    );
    vec![notice]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn raw(headers: &[&str], rows: &[&[&str]]) -> RawFile {
        RawFile {
            name: "fare_rules.txt".to_string(),
            headers: headers.iter().map(|h| h.to_string()).collect(),
            rows: rows.iter().map(|r| r.iter().map(|v| (*v).into()).collect()).collect(),
            ..Default::default()
        }
    }

    fn frl010(file: &RawFile) -> Vec<gtfs_core::Notice> {
        validate_fare_rules(file).into_iter().filter(|n| n.rule_id == "FRL_010").collect()
    }

    /// fare_rules.fare_id is Required; MobilityData reports an empty or whitespace-only value
    /// as missing_required_field. One summary per file: fare_rules has 1.1M rows in mdb-2837.
    #[test]
    fn frl010_summarises_empty_and_whitespace_fare_ids_once() {
        let file = raw(&["fare_id", "route_id"], &[&["", "R1"], &["F1", "R1"], &[" ", "R2"], &["", "R3"]]);
        let hits = frl010(&file);
        assert_eq!(hits.len(), 1, "{hits:?}");
        let n = &hits[0];
        assert_eq!(n.field.as_deref(), Some("fare_id"));
        assert_eq!(n.line, Some(2));
        let d = n.details.as_ref().expect("details");
        assert_eq!(d.get("affected_rows").map(String::as_str), Some("3"));
        assert_eq!(d.get("example_lines").map(String::as_str), Some("2, 4, 5"));
    }

    #[test]
    fn frl010_is_silent_when_every_fare_id_is_filled() {
        assert!(frl010(&raw(&["fare_id", "route_id"], &[&["F1", "R1"]])).is_empty());
    }

    /// Without the column ARC_025 reports the file once; FRL_010 must not repeat it per row.
    #[test]
    fn frl010_is_silent_when_the_column_is_absent() {
        assert!(frl010(&raw(&["route_id"], &[&["R1"]])).is_empty());
    }
}
