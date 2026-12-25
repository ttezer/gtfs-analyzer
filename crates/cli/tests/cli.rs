//! CLI surface tests: flags, filters, exit codes and the JSON envelope.
//!
//! The binary is invoked through `CARGO_BIN_EXE_gtfs-analyzer`, so no extra
//! test-harness dependency is needed. Feed fixtures mirror the minimal feed used
//! by `gtfs-pipeline`'s integration tests.

use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use zip::write::SimpleFileOptions;

/// Fixed validation date — keeps calendar/analytics rules deterministic.
const TODAY: &str = "20260515";

// ── fixtures ──────────────────────────────────────────────────────────────────

static AGENCY: &[u8] =
    b"agency_id,agency_name,agency_url,agency_timezone\n1,Test,http://test.example,UTC\n";
static STOPS: &[u8] =
    b"stop_id,stop_name,stop_lat,stop_lon\nS1,Stop1,41.0,29.0\nS2,Stop2,41.1,29.1\n";
static ROUTES: &[u8] = b"route_id,agency_id,route_short_name,route_type\nR1,1,101,3\n";
static TRIPS: &[u8] = b"route_id,service_id,trip_id\nR1,SVC1,T1\n";
/// `route_id` that routes.txt never declares → TRP_002 (CRITICAL / SPEC),
/// i.e. an R1 publish blocker.
static TRIPS_DANGLING_ROUTE: &[u8] = b"route_id,service_id,trip_id\nR9,SVC1,T1\n";
static STOP_TIMES: &[u8] = b"trip_id,arrival_time,departure_time,stop_id,stop_sequence\n\
      T1,08:00:00,08:00:00,S1,1\nT1,08:10:00,08:10:00,S2,2\n";
static CALENDAR: &[u8] =
    b"service_id,monday,tuesday,wednesday,thursday,friday,saturday,sunday,start_date,end_date\n\
      SVC1,1,1,1,1,1,0,0,20250101,20271231\n";

fn make_zip(files: &[(&str, &[u8])]) -> Vec<u8> {
    let cur = std::io::Cursor::new(Vec::new());
    let mut zw = zip::ZipWriter::new(cur);
    let opts = SimpleFileOptions::default();
    for (name, data) in files {
        zw.start_file(*name, opts).unwrap();
        zw.write_all(data).unwrap();
    }
    zw.finish().unwrap().into_inner()
}

fn base_files(trips: &'static [u8]) -> Vec<(&'static str, &'static [u8])> {
    vec![
        ("agency.txt", AGENCY),
        ("stops.txt", STOPS),
        ("routes.txt", ROUTES),
        ("trips.txt", trips),
        ("stop_times.txt", STOP_TIMES),
        ("calendar.txt", CALENDAR),
    ]
}

/// Writes a fixture ZIP to the temp dir and returns its path.
///
/// Tests run in parallel and several share a fixture, so the write goes to a
/// per-caller temp name and is then renamed into place: a plain `fs::write`
/// truncates the file a concurrent test may already be reading.
fn write_feed(name: &str, files: &[(&str, &[u8])]) -> PathBuf {
    let path = std::env::temp_dir().join(format!("gtfs-cli-test-{name}.zip"));
    let staging = std::env::temp_dir().join(format!(
        "gtfs-cli-test-{name}.{:?}.tmp",
        std::thread::current().id()
    ));

    std::fs::write(&staging, make_zip(files)).unwrap();
    std::fs::rename(&staging, &path).unwrap();
    path
}

fn write_config(name: &str, json: &str) -> PathBuf {
    let path = std::env::temp_dir().join(format!("gtfs-cli-test-config-{name}.json"));
    std::fs::write(&path, json).unwrap();
    path
}

fn feed_ok() -> PathBuf {
    write_feed("ok", &base_files(TRIPS))
}

fn feed_with_critical() -> PathBuf {
    write_feed("critical", &base_files(TRIPS_DANGLING_ROUTE))
}

fn feed_partial() -> PathBuf {
    let files: Vec<_> = base_files(TRIPS)
        .into_iter()
        .filter(|(name, _)| *name != "routes.txt")
        .collect();
    write_feed("partial", &files)
}

fn feed_wrapped() -> PathBuf {
    let files = [
        ("bundle/agency.txt", AGENCY),
        ("bundle/stops.txt", STOPS),
        ("bundle/routes.txt", ROUTES),
        ("bundle/trips.txt", TRIPS),
        ("bundle/stop_times.txt", STOP_TIMES),
        ("bundle/calendar.txt", CALENDAR),
    ];
    write_feed("wrapped", &files)
}

// ── invocation helpers ────────────────────────────────────────────────────────

fn run(args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_gtfs-analyzer"))
        .args(args)
        .output()
        .expect("failed to run gtfs-analyzer")
}

fn validate(feed: &Path, extra: &[&str]) -> Output {
    let mut args = vec!["validate", feed.to_str().unwrap(), "--today", TODAY];
    args.extend_from_slice(extra);
    run(&args)
}

fn stdout_of(out: &Output) -> String {
    String::from_utf8(out.stdout.clone()).unwrap()
}

fn stderr_of(out: &Output) -> String {
    String::from_utf8(out.stderr.clone()).unwrap()
}

fn json_of(out: &Output) -> serde_json::Value {
    serde_json::from_str(&stdout_of(out)).expect("stdout was not valid JSON")
}

fn code(out: &Output) -> i32 {
    out.status.code().expect("process terminated by signal")
}

fn summary_field(text: &str, key: &str) -> Option<String> {
    text.lines()
        .find_map(|line| line.strip_prefix(&format!("{key}: ")))
        .map(str::to_string)
}

// ── basics ────────────────────────────────────────────────────────────────────

#[test]
fn version_flag_is_supported() {
    let out = run(&["--version"]);
    assert_eq!(code(&out), 0);
    assert!(stdout_of(&out).contains(env!("CARGO_PKG_VERSION")));
}

#[test]
fn short_version_flag_is_supported() {
    let out = run(&["-V"]);
    assert_eq!(code(&out), 0);
    assert!(stdout_of(&out).contains(env!("CARGO_PKG_VERSION")));
}

#[test]
fn verbose_version_reports_deterministic_provenance() {
    let out = run(&["--version", "--verbose"]);
    assert_eq!(code(&out), 0);
    let stdout = stdout_of(&out);
    assert!(stdout.contains("commit: "));
    assert!(stdout.contains("provenance-source: "));
    assert!(!stdout.contains("built at"));
}

#[test]
fn missing_feed_file_is_a_cli_error() {
    let out = run(&["validate", "/nonexistent/feed.zip"]);
    assert_eq!(code(&out), 2);
    assert!(String::from_utf8(out.stderr)
        .unwrap()
        .contains("failed to read"));
}

#[test]
fn feed_can_be_piped_through_stdin() {
    use std::process::Stdio;

    let mut child = Command::new(env!("CARGO_BIN_EXE_gtfs-analyzer"))
        .args([
            "validate", "-", "--today", TODAY, "--json", "--class", "spec",
        ])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .expect("failed to spawn gtfs-analyzer");

    child
        .stdin
        .take()
        .unwrap()
        .write_all(&make_zip(&base_files(TRIPS_DANGLING_ROUTE)))
        .unwrap();

    let out = child.wait_with_output().unwrap();
    let json = json_of(&out);

    assert_eq!(json["status"], "ok");
    assert!(!json["notices"].as_array().unwrap().is_empty());
    // Same feed on disk must give the same verdict.
    let from_disk = json_of(&validate(
        &feed_with_critical(),
        &["--json", "--class", "spec"],
    ));
    assert_eq!(
        json["notices"].as_array().unwrap().len(),
        from_disk["notices"].as_array().unwrap().len()
    );
}

#[test]
fn corrupt_zip_is_fatal_with_exit_2() {
    let path = std::env::temp_dir().join("gtfs-cli-test-corrupt.zip");
    std::fs::write(&path, b"not a zip at all").unwrap();

    let out = validate(&path, &["--json"]);
    assert_eq!(code(&out), 2);
    assert_eq!(json_of(&out)["status"], "fatal");
}

#[test]
fn unknown_config_key_is_english_with_lang_en() {
    let config = write_config("unknown", r#"{"bogus_key":true}"#);
    let feed = feed_ok();
    let out = run(&[
        "validate",
        feed.to_str().unwrap(),
        "--today",
        TODAY,
        "--lang",
        "en",
        "--config",
        config.to_str().unwrap(),
    ]);
    assert_eq!(code(&out), 2);
    assert_eq!(
        stderr_of(&out),
        format!(
            "error: invalid config '{}': Unknown config keys: bogus_key\n",
            config.display()
        )
    );
}

#[test]
fn out_of_range_config_value_is_english_with_lang_en() {
    let config = write_config("range", r#"{"max_speed_bus_kmh":99999}"#);
    let feed = feed_ok();
    let out = run(&[
        "validate",
        feed.to_str().unwrap(),
        "--today",
        TODAY,
        "--lang",
        "en",
        "--config",
        config.to_str().unwrap(),
    ]);
    assert_eq!(code(&out), 2);
    assert_eq!(
        stderr_of(&out),
        format!(
            "error: invalid config '{}': 'max_speed_bus_kmh' out of range: 99999 (expected 60-200)\n",
            config.display()
        )
    );
}

#[test]
fn wrapped_feed_partial_root_error_is_english_with_lang_en() {
    let json = json_of(&validate(&feed_wrapped(), &["--json", "--lang", "en"]));
    assert_eq!(json["status"], "partial");
    let errors = json["partial"]["root_structural_errors"]
        .as_array()
        .unwrap();
    assert!(errors
        .iter()
        .any(|error| { error == "GTFS files are not at the ZIP root; root prefix is 'bundle/'" }));
    assert!(errors
        .iter()
        .all(|error| { !error.as_str().unwrap().contains("GTFS dosyaları") }));
}

/// The fatal message used to be Turkish pipeline text and `--lang` did not translate it: an English
/// user saw "ZIP arşivi açılamadı". It is now rendered from a template using the same model as
/// notices; the library's technical detail is preserved as `{detail}`.
#[test]
fn fatal_message_follows_the_requested_language() {
    let path = std::env::temp_dir().join("gtfs-cli-test-corrupt-lang.zip");
    std::fs::write(&path, b"not a zip at all").unwrap();

    let expected = [
        ("en", "The ZIP archive could not be opened"),
        ("fr", "L’archive ZIP n’a pas pu être ouverte"),
        ("ja", "ZIPアーカイブを開けませんでした"),
        ("tr", "ZIP arşivi açılamadı"),
    ];
    for (lang, prefix) in expected {
        let out = validate(&path, &["--json", "--lang", lang]);
        assert_eq!(code(&out), 2);
        let json = json_of(&out);
        let message = json["message"].as_str().unwrap();
        assert!(message.starts_with(prefix), "{lang}: {message}");
        assert!(
            message.contains("invalid ZIP archive"),
            "{lang}: kütüphane ayrıntısı korunmalı: {message}"
        );
        if lang != "tr" {
            assert!(
                !message.contains("açılamadı"),
                "{lang}: Türkçe kaldı: {message}"
            );
        }
        assert_eq!(json["params"]["variant"], "archive", "{lang}");
    }
}

#[test]
fn recoverable_structural_error_is_partial_with_exit_1() {
    let out = validate(&feed_partial(), &["--json"]);
    let json = json_of(&out);

    assert_eq!(code(&out), 1);
    assert_eq!(json["status"], "partial");
    assert_eq!(json["validation_status"], "PARTIAL");
    assert!(json["partial"]["unavailable_files"]
        .as_array()
        .unwrap()
        .iter()
        .any(|file| file == "routes.txt"));
    assert!(
        !json["partial"]["skipped_stages"]
            .as_array()
            .unwrap()
            .iter()
            .any(|stage| stage == "K4-cross-ref"),
        "routes.txt kaybı bağımsız K4 kurallarını aşama olarak kapatmamalı"
    );
    assert!(json["partial"]["skipped_checks"]
        .as_array()
        .unwrap()
        .iter()
        .any(|check| check == "K4::routes"));
    assert!(json["partial"]["skipped_checks"]
        .as_array()
        .unwrap()
        .iter()
        .any(|check| check == "K6::route_headway"));
}

#[test]
fn feed_with_notices_exits_1() {
    let out = validate(&feed_with_critical(), &[]);
    assert_eq!(code(&out), 1);
    assert_eq!(
        summary_field(&stdout_of(&out), "status").as_deref(),
        Some("OK")
    );
}

#[test]
fn summary_and_json_are_mutually_exclusive() {
    let out = validate(&feed_ok(), &["--json", "--summary"]);
    assert_eq!(code(&out), 2, "clap should reject the conflicting pair");
}

// ── JSON envelope ─────────────────────────────────────────────────────────────

#[test]
fn json_envelope_is_flat_and_tagged_by_status() {
    let out = validate(&feed_with_critical(), &["--json"]);
    let json = json_of(&out);

    assert_eq!(json["status"], "ok");
    // Flat: no `Ok` / `Fatal` enum wrapper to unpack.
    assert!(json.get("Ok").is_none());
    assert!(json["notices"].is_array());
    assert!(json["reports"].is_object());
}

/// The envelope version and engine provenance are an external contract (the R
/// package checks `schema_version`): every JSON shape carries them.
#[test]
fn json_envelopes_carry_schema_and_engine_version() {
    let assert_versioned = |json: &serde_json::Value| {
        assert_eq!(json["schema_version"], 1, "{json}");
        assert_eq!(json["engine_version"], env!("CARGO_PKG_VERSION"));
        assert!(json["engine_commit"].as_str().is_some_and(|c| !c.is_empty()));
    };

    let feed = feed_with_critical();
    assert_versioned(&json_of(&validate(&feed, &["--json"])));
    assert_versioned(&json_of(&validate(&feed, &["--compact-json"])));

    let path = std::env::temp_dir().join("gtfs-cli-test-corrupt-versioned.zip");
    std::fs::write(&path, b"not a zip at all").unwrap();
    for flag in ["--json", "--compact-json"] {
        let out = validate(&path, &[flag]);
        assert_eq!(code(&out), 2);
        let json = json_of(&out);
        assert_eq!(json["status"], "fatal");
        assert_versioned(&json);
    }
}

#[test]
fn compact_json_projects_canonical_summary_without_notice_payload() {
    let feed = feed_with_critical();
    let out = validate(&feed, &["--compact-json", "--lang", "en"]);
    assert_eq!(code(&out), 1);
    let json = json_of(&out);
    let full = json_of(&validate(&feed, &["--json", "--lang", "en"]));

    assert_eq!(json["status"], "ok");
    assert_eq!(json["engine"], "gtfs-analyzer");
    assert!(json["engine_commit"].as_str().is_some_and(|commit| !commit.is_empty()));
    assert_eq!(json["analysis"]["lang"], "en");
    assert!(json["partial"].is_null());
    assert!(json.get("notices").is_none());
    assert!(json.get("name_index").is_none());
    assert!(json["metrics"].is_object());
    assert!(json["notice_counts"]["total"].as_u64().unwrap() > 0);
    assert!(json["triggered_rule_count"].as_u64().unwrap() > 0);
    assert!(json["reports"]["r9"]["items"].is_array());
    assert_eq!(json["reports"]["r5"], full["reports"]["r5"]);
    assert_eq!(json["metrics"], full["metrics"]);

    let notices = full["notices"].as_array().unwrap();
    let expected_counts = [
        ("total", notices.len()),
        (
            "CRITICAL",
            notices.iter().filter(|n| n["severity"] == "CRITICAL").count(),
        ),
        (
            "HIGH",
            notices.iter().filter(|n| n["severity"] == "HIGH").count(),
        ),
        (
            "MEDIUM",
            notices.iter().filter(|n| n["severity"] == "MEDIUM").count(),
        ),
        (
            "LOW",
            notices.iter().filter(|n| n["severity"] == "LOW").count(),
        ),
        (
            "INFO",
            notices.iter().filter(|n| n["severity"] == "INFO").count(),
        ),
    ];
    for (key, expected) in expected_counts {
        assert_eq!(json["notice_counts"][key], expected);
    }
}

#[test]
fn compact_json_adds_r9_rule_metadata_and_optional_samples() {
    let json = json_of(&validate(
        &feed_with_critical(),
        &["--compact-json", "--lang", "en", "--samples", "1"],
    ));
    let item = json["reports"]["r9"]["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|item| item["rule_id"] == "TRP_002")
        .expect("fixture must produce a TRP_002 R9 item");

    assert_eq!(item["severity"], "CRITICAL");
    assert_eq!(item["rule_class"], "SPEC");
    assert!(!item["message"].as_str().unwrap().is_empty());
    assert!(!item["remediation"].as_str().unwrap().is_empty());
    let sample = &item["samples"][0];
    for field in [
        "entity_type",
        "entity_id",
        "file",
        "line",
        "field",
        "observed_value",
        "expected_value",
    ] {
        assert!(sample.get(field).is_some(), "missing sample field {field}");
    }
    assert_eq!(sample["entity_type"], "Trip");
    assert_eq!(sample["entity_id"], "T1");
    assert_eq!(sample["file"], "trips.txt");
}

/// The planner card follows `--lang`, Turkish included, while `message`/`remediation`
/// keep their own fallback rules.
#[test]
fn compact_json_adds_the_planner_card_in_the_requested_language() {
    let card_of = |lang: &str| {
        let json = json_of(&validate(
            &feed_with_critical(),
            &["--compact-json", "--lang", lang],
        ));
        json["reports"]["r9"]["items"]
            .as_array()
            .unwrap()
            .iter()
            .find(|item| item["rule_id"] == "TRP_002")
            .expect("fixture must produce a TRP_002 R9 item")["card"]
            .clone()
    };

    let en = card_of("en");
    for field in ["title", "what", "action"] {
        assert!(
            !en[field].as_str().unwrap().is_empty(),
            "en card has no {field}"
        );
    }
    for lang in ["tr", "fr", "es"] {
        let card = card_of(lang);
        assert!(!card["title"].as_str().unwrap().is_empty(), "{lang}");
        assert_ne!(card["title"], en["title"], "{lang} card title is English");
        assert_ne!(
            card["action"], en["action"],
            "{lang} card action is English"
        );
    }
}

#[test]
fn compact_json_omits_samples_without_the_samples_flag() {
    let json = json_of(&validate(&feed_with_critical(), &["--compact-json"]));
    let item = &json["reports"]["r9"]["items"][0];
    assert!(item.get("samples").is_none());
}

#[test]
fn compact_json_marks_source_url_as_url_input() {
    let feed = feed_ok();
    let config_path = std::env::temp_dir().join("gtfs-cli-test-url-config.json");
    std::fs::write(
        &config_path,
        r#"{"source_url":"https://feeds.example.test/gtfs.zip"}"#,
    )
    .unwrap();

    let out = run(&[
        "validate",
        feed.to_str().unwrap(),
        "--today",
        TODAY,
        "--compact-json",
        "--config",
        config_path.to_str().unwrap(),
    ]);
    let _ = std::fs::remove_file(config_path);

    assert_eq!(code(&out), 1);
    let json = json_of(&out);
    assert_eq!(json["analysis"]["input_mode"], "url");
    assert_eq!(json["analysis"]["source_url_provided"], true);
    assert!(json["analysis"]["effective_config"].get("source_url").is_none());
}

#[test]
fn compact_json_resolves_r1_blockers_to_rule_ids() {
    let feed = feed_with_critical();
    let json = json_of(&validate(&feed, &["--compact-json"]));
    let full = json_of(&validate(&feed, &["--json"]));
    let r1 = &json["reports"]["r1"];
    let full_r1 = &full["reports"]["r1"];

    assert_eq!(r1["publishable"], false);
    assert_eq!(
        r1["blocker_notice_count"].as_u64().unwrap(),
        full_r1["blocker_notice_ids"].as_array().unwrap().len() as u64
    );
    let expected_rule_ids: std::collections::BTreeSet<_> = full["notices"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|notice| {
            full_r1["blocker_notice_ids"]
                .as_array()
                .unwrap()
                .iter()
                .any(|id| id == &notice["id"])
        })
        .map(|notice| notice["rule_id"].as_str().unwrap())
        .collect();
    let compact_rule_ids: std::collections::BTreeSet<_> = r1["blocker_rule_ids"]
        .as_array()
        .unwrap()
        .iter()
        .map(|id| id.as_str().unwrap())
        .collect();
    assert_eq!(compact_rule_ids, expected_rule_ids);
    assert!(r1["blocker_rule_ids"]
        .as_array()
        .unwrap()
        .iter()
        .any(|id| id == "TRP_002"));
}

#[test]
fn compact_json_preserves_r9_canonical_order() {
    let feed = feed_with_critical();
    let compact = json_of(&validate(&feed, &["--compact-json"]));
    let full = json_of(&validate(&feed, &["--json"]));
    let compact_items = compact["reports"]["r9"]["items"].as_array().unwrap();
    let full_items = full["reports"]["r9"]["items"].as_array().unwrap();

    assert_eq!(compact_items.len(), full_items.len());
    for (compact_item, full_item) in compact_items.iter().zip(full_items) {
        for field in [
            "rule_id",
            "labels",
            "priority_score",
            "score_delta",
            "pub_score_delta",
            "affected_instance_count",
            "realized_dependent_count",
            "base_effort",
            "fix_effort",
        ] {
            assert_eq!(compact_item[field], full_item[field], "R9 field {field}");
        }
    }
}

#[test]
fn compact_json_rejects_display_filters() {
    let out = validate(&feed_ok(), &["--compact-json", "--class", "spec"]);
    assert_eq!(code(&out), 2);
}

#[test]
fn compact_json_preserves_partial_report() {
    let json = json_of(&validate(&feed_partial(), &["--compact-json"]));
    assert_eq!(json["status"], "partial");
    assert_eq!(json["partial"]["unavailable_files"][0], "routes.txt");
    assert_eq!(json["reports"]["r1"]["coverage_complete"], false);
    assert_eq!(json["metrics"]["coverage_complete"], false);
}

/// A rule that did not run cannot lower the score, so a partly read feed can show
/// `pub_score: 100.0`. The summary says so; a complete run has no such line.
#[test]
fn summary_says_when_scores_come_from_an_incomplete_validation() {
    let partial = stdout_of(&validate(&feed_partial(), &[]));
    let note = partial.find("score_note:").expect("partial run has a score note");
    assert!(note < partial.find("\nscore:").unwrap(), "{partial}");
    assert!(partial.contains("not comparable"), "{partial}");

    assert!(!stdout_of(&validate(&feed_ok(), &[])).contains("score_note:"));
}

#[test]
fn name_index_is_omitted_unless_requested() {
    let feed = feed_with_critical();

    let lean = json_of(&validate(&feed, &["--json"]));
    assert!(lean["name_index"]["stops"].as_object().unwrap().is_empty());

    let full = json_of(&validate(&feed, &["--json", "--include-name-index"]));
    assert!(!full["name_index"]["stops"].as_object().unwrap().is_empty());
}

#[test]
fn pretty_flag_indents_the_json() {
    let out = validate(&feed_with_critical(), &["--json", "--pretty"]);
    assert!(stdout_of(&out).contains("\n  \""));
}

#[test]
fn pretty_flag_also_indents_compact_json() {
    let out = validate(&feed_with_critical(), &["--compact-json", "--pretty"]);
    assert!(stdout_of(&out).contains("\n  \"status\""));
}

#[test]
fn pretty_flag_requires_a_json_output_mode() {
    let out = validate(&feed_ok(), &["--pretty"]);
    assert_eq!(code(&out), 2);
    assert!(String::from_utf8(out.stderr)
        .unwrap()
        .contains("--pretty requires --json or --compact-json"));
}

#[test]
fn output_flag_writes_to_a_file_instead_of_stdout() {
    let dest = std::env::temp_dir().join("gtfs-cli-test-out.json");
    let _ = std::fs::remove_file(&dest);

    let out = validate(
        &feed_with_critical(),
        &["--json", "-o", dest.to_str().unwrap()],
    );
    assert!(stdout_of(&out).is_empty());

    let written: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(&dest).unwrap()).unwrap();
    assert_eq!(written["status"], "ok");
}

// ── filters ───────────────────────────────────────────────────────────────────

#[test]
fn class_filter_keeps_only_the_requested_class() {
    let out = validate(&feed_with_critical(), &["--json", "--class", "spec"]);
    let json = json_of(&out);

    let notices = json["notices"].as_array().unwrap();
    assert!(!notices.is_empty(), "fixture should produce SPEC notices");
    assert!(notices.iter().all(|n| n["rule_class"] == "SPEC"));
    assert_eq!(json["filtered"]["applied"][0], "class=SPEC");
}

#[test]
fn class_filter_accepts_multiple_values() {
    let unfiltered = json_of(&validate(&feed_with_critical(), &["--json"]));
    let filtered = json_of(&validate(
        &feed_with_critical(),
        &["--json", "--class", "spec,interop,quality,analytics"],
    ));

    assert_eq!(
        unfiltered["notices"].as_array().unwrap().len(),
        filtered["notices"].as_array().unwrap().len(),
        "listing every class must keep every notice"
    );
}

#[test]
fn min_severity_keeps_the_severity_and_everything_worse() {
    let out = validate(&feed_with_critical(), &["--json", "--min-severity", "high"]);
    let notices = json_of(&out)["notices"].as_array().unwrap().clone();

    assert!(notices
        .iter()
        .all(|n| n["severity"] == "CRITICAL" || n["severity"] == "HIGH"));
}

#[test]
fn severity_and_min_severity_are_mutually_exclusive() {
    let out = validate(
        &feed_ok(),
        &["--severity", "high", "--min-severity", "high"],
    );
    assert_eq!(code(&out), 2);
}

#[test]
fn unknown_rule_filter_yields_no_notices_and_exit_0() {
    let out = validate(&feed_with_critical(), &["--json", "--rule", "NOPE_999"]);
    assert_eq!(code(&out), 0);
    assert!(json_of(&out)["notices"].as_array().unwrap().is_empty());
}

/// Regression: filters are display-only. Hiding the critical SPEC notices must
/// not flip the publish verdict — that verdict describes the whole feed.
#[test]
fn filtering_does_not_change_the_publish_verdict() {
    let feed = feed_with_critical();

    let unfiltered = json_of(&validate(&feed, &["--json"]));
    assert_eq!(
        unfiltered["reports"]["r1"]["publishable"], false,
        "fixture must contain a critical SPEC blocker for this test to mean anything"
    );

    for filter in [
        vec!["--class", "analytics"],
        vec!["--severity", "info"],
        vec!["--rule", "NOPE_999"],
    ] {
        let mut args = vec!["--json"];
        args.extend_from_slice(&filter);
        let json = json_of(&validate(&feed, &args));

        assert_eq!(
            json["reports"]["r1"]["publishable"], false,
            "filter {filter:?} must not make an unpublishable feed look publishable"
        );
        assert_eq!(
            json["reports"]["r5"]["pub_score"], unfiltered["reports"]["r5"]["pub_score"],
            "filter {filter:?} must not move the scores"
        );
    }
}

#[test]
fn summary_reports_the_active_filter() {
    let out = validate(&feed_with_critical(), &["--class", "spec"]);
    let text = stdout_of(&out);
    assert_eq!(
        summary_field(&text, "filter").as_deref(),
        Some("class=SPEC")
    );
    assert!(text.contains("filter_note:"));
}

// ── exit-code gates ───────────────────────────────────────────────────────────

#[test]
fn fail_on_critical_ignores_lesser_notices() {
    let clean = feed_ok();

    // The clean fixture still emits non-critical findings → default gate fails.
    assert_eq!(code(&validate(&clean, &[])), 1);
    // …but the critical gate stays green.
    assert_eq!(code(&validate(&clean, &["--fail-on", "critical"])), 0);
}

#[test]
fn fail_on_critical_trips_on_a_critical_notice() {
    let out = validate(&feed_with_critical(), &["--fail-on", "critical"]);
    assert_eq!(code(&out), 1);
}

#[test]
fn fail_on_class_gates_on_the_rule_class() {
    let feed = feed_with_critical();
    assert_eq!(code(&validate(&feed, &["--fail-on-class", "spec"])), 1);
}

// ── rules subcommand ──────────────────────────────────────────────────────────

#[test]
fn rules_lists_the_whole_registry() {
    let out = run(&["rules", "--json"]);
    assert_eq!(code(&out), 0);
    let rows = json_of(&out);
    assert_eq!(rows.as_array().unwrap().len(), gtfs_rules::RULES.len());
}

#[test]
fn rules_json_includes_rule_message_and_remediation() {
    let out = run(&["rules", "--json", "--rule", "TRP_002"]);
    let row = &json_of(&out)[0];
    assert_eq!(row["id"], "TRP_002");
    assert!(!row["message"].as_str().unwrap().is_empty());
    assert!(!row["remediation"].as_str().unwrap().is_empty());
}

#[test]
fn rules_json_includes_the_planner_card() {
    let es = &json_of(&run(&[
        "rules", "--json", "--rule", "STM_056", "--lang", "es",
    ]))[0];
    let en = &json_of(&run(&[
        "rules", "--json", "--rule", "STM_056", "--lang", "en",
    ]))[0];
    assert_ne!(es["card"]["title"], en["card"]["title"]);
    assert!(!es["card"]["what"].as_str().unwrap().is_empty());

    // STM_001's card text needs per-finding values, so a rule-level card has no `what`.
    let row = &json_of(&run(&["rules", "--json", "--rule", "STM_001"]))[0];
    assert!(row["card"].get("what").is_none());
    assert!(!row["card"]["action"].as_str().unwrap().is_empty());
}

#[test]
fn rules_filters_by_class_and_severity() {
    let out = run(&[
        "rules",
        "--json",
        "--class",
        "spec",
        "--severity",
        "critical",
    ]);
    let rows = json_of(&out);
    let rows = rows.as_array().unwrap();

    assert!(!rows.is_empty());
    assert!(rows
        .iter()
        .all(|r| r["class"] == "SPEC" && r["severity"] == "CRITICAL"));
}

#[test]
fn rules_exposes_the_authority_source() {
    let out = run(&["rules", "--json", "--rule", "STM_004"]);
    let rows = json_of(&out);
    let row = &rows.as_array().unwrap()[0];

    assert_eq!(row["id"], "STM_004");
    assert_eq!(row["class"], "SPEC");
    // Class-authority invariant: SPEC is only legitimate with GTFS_SPEC authority.
    assert_eq!(row["authority_source"], "GTFS_SPEC");
}

#[test]
fn rules_rejects_an_unknown_rule_id() {
    let out = run(&["rules", "--rule", "NOPE_999"]);
    assert_eq!(code(&out), 2);
    assert!(String::from_utf8(out.stderr)
        .unwrap()
        .contains("unknown rule id"));
}

#[test]
fn rules_text_output_ends_with_a_count() {
    let out = run(&["rules", "--class", "spec"]);
    let text = stdout_of(&out);
    assert!(text.trim_end().ends_with("rules"));
}

// ── --lang ────────────────────────────────────────────────────────────────────

/// The fixture's blocker is TRP_002; its notice carries `{entity_id}`-style
/// placeholders, so this also proves interpolation survives the CLI path.
fn first_spec_notice(feed: &Path, lang: &str) -> serde_json::Value {
    let out = validate(feed, &["--json", "--class", "spec", "--lang", lang]);
    json_of(&out)["notices"][0].clone()
}

/// The default has to be English: the binary is published to crates.io, so an
/// unflagged run is what the rest of the world sees. Turkish stays available
/// behind `--lang tr`.
#[test]
fn lang_defaults_to_english_and_turkish_stays_available() {
    let feed = feed_with_critical();
    let default = json_of(&validate(&feed, &["--json", "--class", "spec"]))["notices"][0].clone();
    let en = first_spec_notice(&feed, "en");
    let tr = first_spec_notice(&feed, "tr");

    assert_eq!(default["title"], en["title"], "default must be English");
    assert_eq!(default["message"], en["message"], "default must be English");
    assert_ne!(default["title"], tr["title"], "Turkish must still differ");
}

#[test]
fn lang_en_translates_title_message_and_remediation() {
    let feed = feed_with_critical();
    let tr = first_spec_notice(&feed, "tr");
    let en = first_spec_notice(&feed, "en");

    assert_eq!(en["rule_id"], tr["rule_id"], "same notice, different text");
    for field in ["title", "message", "remediation"] {
        assert_ne!(en[field], tr[field], "{field} should be translated");
        assert!(
            en[field].as_str().unwrap().is_ascii(),
            "expected English {field}, got: {}",
            en[field]
        );
    }
    // Placeholders resolved from the notice, not left as `{entity_id}`.
    let message = en["message"].as_str().unwrap();
    assert!(!message.contains('{'), "unfilled placeholder in: {message}");
    assert!(message.contains("R9"), "entity not interpolated: {message}");
}

#[test]
fn lang_ja_differs_from_both_tr_and_en() {
    let feed = feed_with_critical();
    let ja = first_spec_notice(&feed, "ja");

    assert_ne!(ja["message"], first_spec_notice(&feed, "tr")["message"]);
    assert_ne!(ja["message"], first_spec_notice(&feed, "en")["message"]);
    assert!(!ja["message"].as_str().unwrap().contains('{'));
}

#[test]
fn rules_subcommand_honours_lang() {
    let default = json_of(&run(&["rules", "--json", "--rule", "TRP_002"]));
    let tr = json_of(&run(&[
        "rules", "--json", "--rule", "TRP_002", "--lang", "tr",
    ]));
    let en = json_of(&run(&[
        "rules", "--json", "--rule", "TRP_002", "--lang", "en",
    ]));

    assert_eq!(
        default[0]["title"], en[0]["title"],
        "default must be English"
    );
    assert_ne!(en[0]["title"], tr[0]["title"]);
    assert!(en[0]["title"].as_str().unwrap().is_ascii());
}

/// French is a complete dictionary (611/611 across titles, messages and
/// remediations), enforced by the coverage gate in `i18n.rs`. What must never
/// happen is a Turkish leak, a silent fall-through to English, or an unresolved
/// `{placeholder}` reaching the user.
///
/// Deliberately no `is_ascii()` assertion here — the pattern used for `en`
/// would fail on French accents (é, à, ç).
#[test]
fn lang_fr_translates_and_never_leaks_turkish_or_placeholders() {
    let feed = feed_with_critical();
    let fr = first_spec_notice(&feed, "fr");
    let tr = first_spec_notice(&feed, "tr");
    let en = first_spec_notice(&feed, "en");

    assert_ne!(
        fr["title"], tr["title"],
        "French title must differ from Turkish"
    );
    // `fr` is a COMPLETE dictionary (see the coverage gate in i18n.rs), so it must
    // not silently fall through to the English fallback either.
    assert_ne!(
        fr["title"], en["title"],
        "French title must differ from English"
    );

    for field in ["title", "message", "remediation"] {
        let text = fr[field].as_str().unwrap_or_default();
        assert!(
            !text.contains('{'),
            "unresolved placeholder in fr {field}: {text}"
        );
        assert!(
            !text.contains(['ş', 'ğ', 'İ', 'ı']),
            "Turkish leaked into fr {field}: {text}"
        );
    }
}

#[test]
fn unknown_lang_is_rejected() {
    let out = validate(&feed_ok(), &["--lang", "de"]);
    assert_eq!(code(&out), 2);
}

// ── --max-notices-per-rule ────────────────────────────────────────────────────

/// Notice ids each agency points at through `agency_breakdown.notice_indices`.
fn agency_notice_ids(json: &serde_json::Value) -> Vec<(String, Vec<String>)> {
    let notices = json["notices"].as_array().unwrap();
    json["agency_breakdown"]["agencies"]
        .as_array()
        .unwrap()
        .iter()
        .map(|agency| {
            let ids = agency["notice_indices"]
                .as_array()
                .unwrap()
                .iter()
                .map(|i| notices[i.as_u64().unwrap() as usize]["id"].as_str().unwrap().to_owned())
                .collect();
            (agency["agency_id"].as_str().unwrap().to_owned(), ids)
        })
        .collect()
}

#[test]
fn max_notices_per_rule_caps_output_but_keeps_full_verdicts() {
    let feed = feed_with_critical();
    let full = json_of(&validate(&feed, &["--json"]));
    let capped = json_of(&validate(&feed, &["--json", "--max-notices-per-rule", "1"]));

    let count = |json: &serde_json::Value, rule: &str| {
        json["notices"].as_array().unwrap().iter().filter(|n| n["rule_id"] == rule).count()
    };
    assert_eq!(count(&full, "ARC_011"), 6, "fixture must fire ARC_011 more than once");
    assert_eq!(count(&capped, "ARC_011"), 1);
    assert_eq!(capped["capped_totals"]["ARC_011"], 6);

    // Verdicts are computed before the cap.
    assert_eq!(capped["reports"]["r5"], full["reports"]["r5"]);
    assert_eq!(capped["reports"]["r1"]["publishable"], false);
    assert_eq!(capped["reports"]["r9"]["items"].as_array().unwrap().len(),
               full["reports"]["r9"]["items"].as_array().unwrap().len());
    for (a, b) in capped["reports"]["r9"]["items"].as_array().unwrap().iter()
        .zip(full["reports"]["r9"]["items"].as_array().unwrap())
    {
        assert_eq!(a["rule_id"], b["rule_id"]);
        assert_eq!(a["score_delta"], b["score_delta"]);
        assert_eq!(a["affected_instance_count"], b["affected_instance_count"]);
    }

    // Every id the output refers to resolves to a carried notice.
    let ids: std::collections::HashSet<&str> = capped["notices"]
        .as_array()
        .unwrap()
        .iter()
        .map(|n| n["id"].as_str().unwrap())
        .collect();
    for id in capped["reports"]["r1"]["blocker_notice_ids"].as_array().unwrap() {
        assert!(ids.contains(id.as_str().unwrap()));
    }
    for report in ["r2", "r3", "r4", "r7", "r8"] {
        for item in capped["reports"][report]["items"].as_array().unwrap() {
            assert!(ids.contains(item["notice_id"].as_str().unwrap()), "{report} dangling id");
        }
    }

    // Agency indices point at the same notices as in the full output.
    let full_by_agency = agency_notice_ids(&full);
    for (agency, kept) in agency_notice_ids(&capped) {
        let expected: Vec<String> = full_by_agency
            .iter()
            .find(|(a, _)| *a == agency)
            .unwrap()
            .1
            .iter()
            .filter(|id| ids.contains(id.as_str()))
            .cloned()
            .collect();
        assert_eq!(kept, expected, "agency {agency}");
    }
}

#[test]
fn max_notices_per_rule_requires_json_and_a_positive_value() {
    let feed = feed_ok();
    assert_eq!(code(&validate(&feed, &["--max-notices-per-rule", "5"])), 2);
    assert_eq!(code(&validate(&feed, &["--json", "--max-notices-per-rule", "0"])), 2);
}

#[test]
fn rule_filter_renumbers_agency_notice_indices() {
    let feed = feed_with_critical();
    let full = json_of(&validate(&feed, &["--json"]));
    let filtered = json_of(&validate(&feed, &["--json", "--rule", "ARC_011"]));
    let ids: std::collections::HashSet<String> = filtered["notices"]
        .as_array()
        .unwrap()
        .iter()
        .map(|n| n["id"].as_str().unwrap().to_owned())
        .collect();
    let full_by_agency = agency_notice_ids(&full);
    for (agency, kept) in agency_notice_ids(&filtered) {
        let expected: Vec<String> = full_by_agency
            .iter()
            .find(|(a, _)| *a == agency)
            .unwrap()
            .1
            .iter()
            .filter(|id| ids.contains(*id))
            .cloned()
            .collect();
        assert_eq!(kept, expected, "agency {agency}");
    }
}

/// The exit code stays 0 (see above), so a typo is only visible on stderr.
#[test]
fn unknown_rule_filter_warns_on_stderr() {
    for id in ["YOK_999", "arc_011"] {
        let out = validate(&feed_with_critical(), &["--json", "--rule", id]);
        assert!(stderr_of(&out).contains(id), "{}", stderr_of(&out));
        assert_eq!(json_of(&out)["notices"].as_array().unwrap().len(), 0);
    }
    let out = validate(&feed_with_critical(), &["--json", "--rule", "ARC_011"]);
    assert!(stderr_of(&out).is_empty());
}

/// STM_004 comes once per trip with its rows in `instance_count`; a filter that keeps all of the
/// rule's notices must not turn 3 rows into 1.
#[test]
fn filter_keeps_the_real_count_of_grouped_findings() {
    let mut files = base_files(b"route_id,service_id,trip_id\nR1,SVC1,T1\n");
    for file in &mut files {
        if file.0 == "stop_times.txt" {
            file.1 = b"trip_id,arrival_time,departure_time,stop_id,stop_sequence\nT1,08:00:00,bad,S1,1\nT1,08:10:00,bad,S2,2\nT1,08:20:00,bad,S1,3\n";
        }
    }
    let feed = write_feed("grouped", &files);
    let affected = |extra: &[&str]| {
        let json = json_of(&validate(&feed, extra));
        json["reports"]["r9"]["items"].as_array().unwrap().iter()
            .find(|item| item["rule_id"] == "STM_004")
            .map(|item| item["affected_instance_count"].clone())
    };
    let full = affected(&["--json"]);
    assert_eq!(full, Some(serde_json::json!(3)));
    assert_eq!(affected(&["--json", "--rule", "STM_004"]), full);
}

/// Reduced coverage is never a pass, whatever `--fail-on*` asks for.
#[test]
fn partial_run_exits_1_with_fail_on() {
    let feed = feed_partial();
    let json = json_of(&validate(&feed, &["--json"]));
    assert_eq!(json["status"], "partial");
    let out = validate(&feed, &["--json", "--rule", "ARC_039", "--fail-on", "critical"]);
    assert_eq!(json_of(&out)["notices"].as_array().unwrap().len(), 0);
    assert_eq!(code(&out), 1);
}

/// STM_028 is Info for the rail trip and High for the bus trip. A cap of one keeps the rail
/// finding only; the hidden High one must still fail the run.
#[test]
fn fail_on_sees_findings_left_out_by_the_cap() {
    let mut files = base_files(b"route_id,service_id,trip_id\nR0,SVC1,A_RAIL\nR1,SVC1,B_BUS\n");
    for file in &mut files {
        match file.0 {
            "routes.txt" => file.1 = b"route_id,agency_id,route_short_name,route_type\nR0,A1,0,2\nR1,A1,1,3\n",
            "stop_times.txt" => file.1 = b"trip_id,arrival_time,departure_time,stop_id,stop_sequence\nA_RAIL,01:00:00,01:00:00,S1,1\nA_RAIL,90:00:00,90:00:00,S2,2\nB_BUS,01:00:00,01:00:00,S1,1\nB_BUS,90:00:00,90:00:00,S2,2\n",
            _ => {}
        }
    }
    let feed = write_feed("mixed-severity-cap", &files);
    let args = ["--json", "--rule", "STM_028", "--fail-on", "high"];
    let full = validate(&feed, &args);
    assert_eq!(json_of(&full)["notices"].as_array().unwrap().len(), 2);
    assert_eq!(code(&full), 1);
    let capped = validate(&feed, &[&args[..], &["--max-notices-per-rule", "1"]].concat());
    assert_eq!(json_of(&capped)["notices"][0]["severity"], "INFO");
    assert_eq!(code(&capped), 1);
}
