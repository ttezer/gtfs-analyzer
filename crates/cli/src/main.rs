use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use chrono::{Datelike, Local};
use clap::{ArgAction, Args, CommandFactory, Parser, Subcommand, ValueEnum};
use gtfs_config::{merge_delta, GtfsJpProfile, ValidatorConfig};
use gtfs_core::i18n::{RuleCard, RuleCards};
use gtfs_core::{
    AuthoritySource, Notice, RuleClass, Severity, ValidateResult, ValidationResult,
    ValidationStatus,
};
use gtfs_pipeline::{validate_bytes_with_clock, ValidationClock};

mod feed_bytes;
use feed_bytes::read_feed;
use gtfs_rules::RULES;
use serde::Serialize;

mod i18n;
use i18n::{LangArg, Translator};

mod provenance {
    include!(concat!(env!("OUT_DIR"), "/provenance.rs"));
}

#[derive(Debug, Parser)]
#[command(name = "gtfs-analyzer", disable_version_flag = true)]
#[command(about = "GTFS feed validator CLI")]
struct Cli {
    /// Print the package version.
    #[arg(short = 'V', long, action = ArgAction::SetTrue)]
    version: bool,

    /// Include deterministic build provenance with --version.
    #[arg(long, requires = "version")]
    verbose: bool,

    #[command(subcommand)]
    command: Option<Command>,
}

#[derive(Debug, Clone, Copy, ValueEnum)]
enum GtfsJpProfileArg {
    Auto,
    V3,
    V4,
}

impl From<GtfsJpProfileArg> for GtfsJpProfile {
    fn from(value: GtfsJpProfileArg) -> Self {
        match value {
            GtfsJpProfileArg::Auto => Self::Auto,
            GtfsJpProfileArg::V3 => Self::V3,
            GtfsJpProfileArg::V4 => Self::V4,
        }
    }
}

#[derive(Debug, Subcommand)]
enum Command {
    /// Validate a GTFS ZIP feed.
    Validate(ValidateArgs),
    /// List the rule registry (id, severity, class, authority source, title).
    Rules(RulesArgs),
}

#[derive(Debug, Args)]
struct ValidateArgs {
    /// Path to the GTFS ZIP feed, or `-` to read it from stdin.
    feed: PathBuf,

    /// Emit the full result as JSON.
    #[arg(long, conflicts_with = "compact_json")]
    json: bool,

    /// Emit the canonical compact JSON projection for machine consumers.
    #[arg(long, conflicts_with_all = [
        "json", "summary", "rule", "severity", "min_severity", "class"
    ])]
    compact_json: bool,

    /// Emit a short text summary. This is also the default when --json is absent.
    #[arg(long, conflicts_with = "json")]
    summary: bool,

    /// Keep only notices with this rule id.
    #[arg(long)]
    rule: Option<String>,

    /// Keep only notices with exactly this severity.
    #[arg(long, conflicts_with = "min_severity")]
    severity: Option<SeverityArg>,

    /// Keep notices at this severity or worse (critical is the worst).
    #[arg(long)]
    min_severity: Option<SeverityArg>,

    /// Keep only notices in these rule classes (repeatable, comma separated).
    #[arg(long, value_delimiter = ',')]
    class: Vec<RuleClassArg>,

    /// Disable these rule checks in the validation result (repeatable, comma separated).
    #[arg(long, value_delimiter = ',')]
    disable_rule: Vec<String>,

    /// Disable these rule checks only for detected GTFS-JP feeds (repeatable, comma separated).
    #[arg(long, value_delimiter = ',')]
    disable_rule_gtfs_jp: Vec<String>,

    /// Exit 1 only when a notice at this severity or worse exists.
    #[arg(long)]
    fail_on: Option<SeverityArg>,

    /// Exit 1 only when a notice in one of these rule classes exists.
    #[arg(long, value_delimiter = ',')]
    fail_on_class: Vec<RuleClassArg>,

    /// Pretty-print the JSON output.
    #[arg(long)]
    pretty: bool,

    /// Include name_index (stop/route/shape lookup tables) in the JSON output.
    /// Omitted by default: on large feeds it dominates the payload.
    #[arg(long, requires = "json")]
    include_name_index: bool,

    /// Keep at most this many notices per rule in the JSON output (the web UI uses 500).
    /// Scores and the publishability verdict are still computed over every notice;
    /// real counts of truncated rules are reported in capped_totals.
    #[arg(long, requires = "json", value_parser = clap::value_parser!(u32).range(1..))]
    max_notices_per_rule: Option<u32>,

    /// Include the first N root-cause findings for every R9 item in compact JSON.
    #[arg(long, requires = "compact_json", value_parser = clap::value_parser!(u32).range(1..))]
    samples: Option<u32>,

    /// Write the output to this file instead of stdout.
    #[arg(long, short = 'o')]
    output: Option<PathBuf>,

    /// Language for notice titles, messages and remediations.
    #[arg(long, value_enum, default_value = "en")]
    lang: LangArg,

    /// JSON config delta to merge over ValidatorConfig::default().
    #[arg(long)]
    config: Option<PathBuf>,

    /// GTFS-JP rule profile. This explicit CLI value overrides the config file.
    #[arg(long, value_enum)]
    gtfs_jp_profile: Option<GtfsJpProfileArg>,

    /// Validation date as YYYYMMDD. Defaults to the current date in the feed's agency_timezone
    /// (the local date when the feed has no valid timezone).
    #[arg(long, value_parser = parse_today)]
    today: Option<u32>,
}

#[derive(Debug, Args)]
struct RulesArgs {
    /// Emit the registry as JSON.
    #[arg(long)]
    json: bool,

    /// Keep only rules in these classes (repeatable, comma separated).
    #[arg(long, value_delimiter = ',')]
    class: Vec<RuleClassArg>,

    /// Keep only rules with exactly this severity.
    #[arg(long, conflicts_with = "min_severity")]
    severity: Option<SeverityArg>,

    /// Keep rules at this severity or worse (critical is the worst).
    #[arg(long)]
    min_severity: Option<SeverityArg>,

    /// Keep only the rule with this id.
    #[arg(long)]
    rule: Option<String>,

    /// Pretty-print the JSON output.
    #[arg(long, requires = "json")]
    pretty: bool,

    /// Write the output to this file instead of stdout.
    #[arg(long, short = 'o')]
    output: Option<PathBuf>,

    /// Language for rule titles.
    #[arg(long, value_enum, default_value = "en")]
    lang: LangArg,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
enum SeverityArg {
    Critical,
    High,
    Medium,
    Low,
    Info,
}

impl From<SeverityArg> for Severity {
    fn from(value: SeverityArg) -> Self {
        match value {
            SeverityArg::Critical => Severity::Kritik,
            SeverityArg::High => Severity::Yuksek,
            SeverityArg::Medium => Severity::Orta,
            SeverityArg::Low => Severity::Dusuk,
            SeverityArg::Info => Severity::Bilgi,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
enum RuleClassArg {
    Spec,
    Interop,
    Quality,
    Analytics,
}

impl From<RuleClassArg> for RuleClass {
    fn from(value: RuleClassArg) -> Self {
        match value {
            RuleClassArg::Spec => RuleClass::Spec,
            RuleClassArg::Interop => RuleClass::Interop,
            RuleClassArg::Quality => RuleClass::Quality,
            RuleClassArg::Analytics => RuleClass::Analytics,
        }
    }
}

/// Machine-readable severity token; matches the `Severity` serde representation.
fn severity_str(severity: Severity) -> &'static str {
    match severity {
        Severity::Kritik => "CRITICAL",
        Severity::Yuksek => "HIGH",
        Severity::Orta => "MEDIUM",
        Severity::Dusuk => "LOW",
        Severity::Bilgi => "INFO",
    }
}

/// Machine-readable rule class token; matches the `RuleClass` serde representation.
fn class_str(class: RuleClass) -> &'static str {
    match class {
        RuleClass::Spec => "SPEC",
        RuleClass::Interop => "INTEROP",
        RuleClass::Quality => "QUALITY",
        RuleClass::Analytics => "ANALYTICS",
    }
}

fn authority_str(source: AuthoritySource) -> &'static str {
    match source {
        AuthoritySource::GtfsSpec => "GTFS_SPEC",
        AuthoritySource::GtfsBestPractice => "GTFS_BEST_PRACTICE",
        AuthoritySource::MobilitydataParity => "MOBILITYDATA_PARITY",
        AuthoritySource::GoogleTransitInterop => "GOOGLE_TRANSIT_INTEROP",
        AuthoritySource::RegionalProfile => "REGIONAL_PROFILE",
        AuthoritySource::ProjectQuality => "PROJECT_QUALITY",
        AuthoritySource::ProjectAnalytics => "PROJECT_ANALYTICS",
        AuthoritySource::Unknown => "UNKNOWN",
    }
}

fn main() -> ExitCode {
    let cli = Cli::parse();
    if cli.version {
        print_version(cli.verbose);
        return ExitCode::SUCCESS;
    }

    let Some(command) = cli.command else {
        let mut help = Cli::command();
        let _ = help.print_help();
        return ExitCode::from(2);
    };

    match command {
        Command::Validate(args) => run_validate(args),
        Command::Rules(args) => run_rules(args),
    }
}

fn print_version(verbose: bool) {
    println!("gtfs-analyzer {}", env!("CARGO_PKG_VERSION"));
    if verbose {
        println!("commit: {}", provenance::COMMIT);
        println!("provenance-source: {}", provenance::SOURCE);
    }
}

// ── validate ──────────────────────────────────────────────────────────────────

/// Notice-level filters. These are *display* filters: they never change the
/// publish decision (R1) or the scores (R5), which always describe the whole feed.
#[derive(Debug, Default)]
struct Filters {
    rule: Option<String>,
    severity: Option<Severity>,
    min_severity: Option<Severity>,
    classes: Vec<RuleClass>,
}

impl Filters {
    fn is_empty(&self) -> bool {
        self.rule.is_none()
            && self.severity.is_none()
            && self.min_severity.is_none()
            && self.classes.is_empty()
    }

    fn matches(&self, notice: &Notice) -> bool {
        if let Some(rule) = &self.rule {
            if notice.rule_id != *rule {
                return false;
            }
        }
        if let Some(wanted) = self.severity {
            if notice.severity != wanted {
                return false;
            }
        }
        // `Severity` orders worst-first (Kritik is the smallest variant), so
        // "at least as severe as X" is `notice.severity <= X`.
        if let Some(floor) = self.min_severity {
            if notice.severity > floor {
                return false;
            }
        }
        self.classes.is_empty() || self.classes.contains(&notice.rule_class)
    }

    fn describe(&self) -> Vec<String> {
        let mut parts = Vec::new();
        if let Some(rule) = &self.rule {
            parts.push(format!("rule={rule}"));
        }
        if let Some(severity) = self.severity {
            parts.push(format!("severity={}", severity_str(severity)));
        }
        if let Some(floor) = self.min_severity {
            parts.push(format!("min_severity={}", severity_str(floor)));
        }
        if !self.classes.is_empty() {
            let joined: Vec<&str> = self.classes.iter().map(|c| class_str(*c)).collect();
            parts.push(format!("class={}", joined.join(",")));
        }
        parts
    }
}

fn run_validate(args: ValidateArgs) -> ExitCode {
    if args.pretty && !args.json && !args.compact_json {
        return cli_error("--pretty requires --json or --compact-json".to_owned());
    }
    if let Some(rule) = args.rule.as_deref().filter(|rule| gtfs_rules::get_rule(rule).is_none()) {
        // Exit code and output stay as they were: scripts depend on them.
        eprintln!("warning: --rule: '{rule}' is not a known rule id; no notice can match");
    }
    let zip_bytes = match read_feed(&args.feed) {
        Ok(bytes) => bytes,
        Err(err) => return cli_error(err),
    };

    let mut config = match load_config(args.config.as_ref()) {
        Ok(config) => config,
        Err(err) => return cli_error(err),
    };
    if let Some(profile) = args.gtfs_jp_profile {
        config.gtfs_jp_profile = profile.into();
    }
    if !args.disable_rule.is_empty() {
        config.disabled_rule_ids.extend(args.disable_rule);
        config.disabled_rule_ids.sort_unstable();
        config.disabled_rule_ids.dedup();
    }
    if !args.disable_rule_gtfs_jp.is_empty() {
        config.disabled_rule_ids_gtfs_jp.extend(args.disable_rule_gtfs_jp);
        config.disabled_rule_ids_gtfs_jp.sort_unstable();
        config.disabled_rule_ids_gtfs_jp.dedup();
    }

    // Parsed before the pipeline runs: a broken dictionary should fail fast
    // rather than after a multi-minute validation.
    let translator = match Translator::new(args.lang.into()) {
        Ok(translator) => translator,
        Err(err) => return cli_error(err),
    };

    suppress_pipeline_timing_by_default();

    // --today is used verbatim; otherwise "today" is now in the feed's agency_timezone
    // (machine-local date only when the feed has no valid zone).
    let clock = match args.today {
        Some(today) => ValidationClock::Fixed(today),
        None => ValidationClock::Now {
            utc_epoch_secs: chrono::Utc::now().timestamp(),
            local_fallback: today_yyyymmdd(),
            zone_date: gtfs_pipeline::validation_date::chrono_zone_date,
        },
    };
    let mut result = validate_bytes_with_clock(&zip_bytes, &config, clock, args.include_name_index);
    let today = match &result {
        ValidateResult::Ok(vr) => vr.validation_date,
        ValidateResult::Fatal(_) => args.today.unwrap_or_else(today_yyyymmdd),
    };

    let filters = Filters {
        rule: args.rule.clone(),
        severity: args.severity.map(Into::into),
        min_severity: args.min_severity.map(Into::into),
        classes: args.class.iter().copied().map(Into::into).collect(),
    };
    apply_filters(&mut result, &filters);
    // Decided before the cap: a finding left out of the output still fails the run.
    let fail_on_class: Vec<RuleClass> = args.fail_on_class.iter().copied().map(Into::into).collect();
    let exit = exit_code(&result, args.fail_on.map(Into::into), &fail_on_class);
    if let (Some(cap), ValidateResult::Ok(vr)) = (args.max_notices_per_rule, &mut result) {
        cap_notices_per_rule(vr, cap);
    }

    // After filtering: no point translating notices that were dropped.
    if let (Some(translator), ValidateResult::Fatal(err)) = (&translator, &mut result) {
        translator.translate_fatal(err);
    }
    if let (Some(translator), ValidateResult::Ok(vr)) = (&translator, &mut result) {
        for notice in &mut vr.notices {
            translator.translate(notice);
        }
    }

    if args.json && !args.compact_json {
        gtfs_pipeline::diagnostic_mem_log("CLI before JSON write");
        if let Err(err) = write_json_result(&result, &filters, args.pretty, args.output.as_deref()) {
            return cli_error(err);
        }
        gtfs_pipeline::diagnostic_mem_log("CLI after JSON write");
        std::mem::forget(result);
        return exit;
    }

    let rendered = if args.compact_json {
        match render_compact_json(&result, &config, today, args.lang, args.pretty, args.samples) {
            Ok(json) => json,
            Err(err) => return cli_error(err),
        }
    } else {
        render_summary(&result, &filters)
    };

    if let Err(err) = write_output(&rendered, args.output.as_deref()) {
        return cli_error(err);
    }
    // The process ends here: freeing a million findings first only delays the exit.
    std::mem::forget(result);
    exit
}

fn load_config(path: Option<&PathBuf>) -> Result<ValidatorConfig, String> {
    let base = ValidatorConfig::default();
    let Some(path) = path else {
        return Ok(base);
    };

    let delta = std::fs::read_to_string(path)
        .map_err(|err| format!("failed to read config '{}': {err}", path.display()))?;
    merge_delta(&base, &delta).map_err(|err| format!("invalid config '{}': {err}", path.display()))
}

fn apply_filters(result: &mut ValidateResult, filters: &Filters) {
    let ValidateResult::Ok(vr) = result else {
        return;
    };

    if filters.is_empty() {
        return;
    }

    retain_notices(vr, |notice| filters.matches(notice));
    prune_reports(vr);
}

/// Drops report rows whose notice was filtered out.
///
/// R1 (`publishable` / `blocker_notice_ids`) and R5 (scores) are deliberately
/// left alone: they are verdicts about the whole feed. Recomputing them over a
/// filtered subset used to report `publishable: true` for a feed with critical
/// blockers whenever a `--rule`/`--severity` filter hid them.
fn prune_reports(vr: &mut ValidationResult) {
    let kept_notice_ids: HashSet<&str> =
        vr.notices.iter().map(|notice| notice.id.as_str()).collect();

    vr.reports
        .r2
        .items
        .retain(|item| kept_notice_ids.contains(item.notice_id.as_str()));
    vr.reports
        .r3
        .items
        .retain(|item| kept_notice_ids.contains(item.notice_id.as_str()));
    vr.reports
        .r4
        .items
        .retain(|item| kept_notice_ids.contains(item.notice_id.as_str()));
    vr.reports
        .r7
        .items
        .retain(|item| kept_notice_ids.contains(item.notice_id.as_str()));
    vr.reports
        .r8
        .items
        .retain(|item| kept_notice_ids.contains(item.notice_id.as_str()));

    let instances: BTreeMap<&str, u32> = vr
        .notices
        .iter()
        .filter_map(|n| {
            let count = n.details.as_ref()?.get("instance_count")?.parse().ok()?;
            Some((n.id.as_str(), count))
        })
        .collect();
    for item in &mut vr.reports.r9.items {
        let before = item.notice_ids.len();
        item.notice_ids
            .retain(|id| kept_notice_ids.contains(id.as_str()));
        if item.notice_ids.len() != before {
            // One finding may stand for many rows (`instance_count`).
            item.affected_instance_count = item
                .notice_ids
                .iter()
                .map(|id| instances.get(id.as_str()).copied().filter(|&c| c > 0).unwrap_or(1))
                .sum();
        }
    }
    vr.reports
        .r9
        .items
        .retain(|item| !item.notice_ids.is_empty());
}

/// Drops notices and keeps `agency_breakdown` consistent with the shorter array:
/// `agency_notice_indices` are positions in `notices`, so they are renumbered, and
/// `displayed_sample_count` is recounted over the notices actually carried.
fn retain_notices(vr: &mut ValidationResult, mut keep: impl FnMut(&Notice) -> bool) {
    let mut new_index: Vec<Option<u32>> = Vec::with_capacity(vr.notices.len());
    let mut next = 0u32;
    for notice in &vr.notices {
        if keep(notice) {
            new_index.push(Some(next));
            next += 1;
        } else {
            new_index.push(None);
        }
    }
    let mut position = 0;
    vr.notices.retain(|_| {
        position += 1;
        new_index[position - 1].is_some()
    });

    let breakdown = &mut vr.agency_breakdown;
    for indices in &mut breakdown.agency_notice_indices {
        *indices = indices
            .iter()
            .filter_map(|&old| new_index.get(old as usize).copied().flatten())
            .collect();
    }
    for counts in breakdown.rules.values_mut() {
        counts.displayed_sample_count = 0;
    }
    for notice in &vr.notices {
        if let Some(counts) = breakdown.rules.get_mut(&notice.rule_id) {
            counts.displayed_sample_count += 1;
        }
    }
}

/// Keeps the first `cap` notices of each rule (canonical K7 order) and records the
/// real count of every truncated rule in `capped_totals`, as the web UI does.
///
/// Unlike the WASM path, the cap runs after K7: R1/R5/R9 verdicts and deltas stay
/// those of the full notice list. Report rows and id lists are trimmed to the kept
/// notices; R9 `affected_instance_count` keeps the real figure.
fn cap_notices_per_rule(vr: &mut ValidationResult, cap: u32) {
    let mut seen: BTreeMap<String, u32> = BTreeMap::new();
    retain_notices(vr, |notice| {
        let count = seen.entry(notice.rule_id.clone()).or_insert(0);
        *count += 1;
        *count <= cap
    });
    for (rule_id, total) in seen {
        if total > cap {
            let entry = vr.capped_totals.entry(rule_id).or_insert(0);
            *entry = (*entry).max(total);
        }
    }

    let kept: HashSet<&str> = vr.notices.iter().map(|notice| notice.id.as_str()).collect();
    let reports = &mut vr.reports;
    reports.r1.blocker_notice_ids.retain(|id| kept.contains(id.as_str()));
    reports.r2.items.retain(|item| kept.contains(item.notice_id.as_str()));
    reports.r3.items.retain(|item| kept.contains(item.notice_id.as_str()));
    reports.r4.items.retain(|item| kept.contains(item.notice_id.as_str()));
    reports.r7.items.retain(|item| kept.contains(item.notice_id.as_str()));
    reports.r8.items.retain(|item| kept.contains(item.notice_id.as_str()));
    for item in &mut reports.r9.items {
        item.notice_ids.retain(|id| kept.contains(id.as_str()));
    }
}

// ── output ────────────────────────────────────────────────────────────────────

/// Flat JSON envelope. Deliberately *not* `ValidateResult`'s serde shape: that
/// one is an externally tagged enum (`{"Ok":{…}}` / `{"Fatal":{…}}`) consumed by
/// the WASM/UI boundary, which must keep its representation.
/// Version of the JSON envelope layout (`--json` and `--compact-json`). Bump it only
/// when an existing field is removed, renamed or changes meaning; adding a field
/// does not change it. External consumers (the R package among them) check it.
const JSON_SCHEMA_VERSION: u32 = 1;

#[derive(Serialize)]
struct JsonOk<'a> {
    status: &'static str,
    schema_version: u32,
    engine_version: &'static str,
    engine_commit: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    filtered: Option<FilterMeta>,
    #[serde(flatten)]
    result: &'a ValidationResult,
}

#[derive(Serialize)]
struct JsonFatal<'a> {
    status: &'static str,
    schema_version: u32,
    engine_version: &'static str,
    engine_commit: &'static str,
    code: &'a gtfs_core::FatalCode,
    message: &'a str,
    #[serde(skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    params: &'a std::collections::BTreeMap<String, String>,
}

#[derive(Serialize)]
struct CompactJsonOk {
    status: &'static str,
    schema_version: u32,
    engine: &'static str,
    engine_version: String,
    engine_commit: &'static str,
    validation_date: u32,
    partial: Option<gtfs_core::PartialReport>,
    analysis: CompactAnalysis,
    reports: CompactReports,
    metrics: gtfs_core::FeedMetrics,
    notice_counts: NoticeCounts,
    triggered_rule_count: usize,
}

#[derive(Serialize)]
struct CompactAnalysis {
    today: u32,
    lang: &'static str,
    input_mode: &'static str,
    source_url_provided: bool,
    effective_config: serde_json::Value,
}

#[derive(Serialize)]
struct CompactReports {
    r1: CompactR1,
    r5: gtfs_core::R5Report,
    r9: CompactR9,
}

#[derive(Serialize)]
struct CompactR1 {
    publishable: bool,
    coverage_complete: bool,
    blocker_notice_count: usize,
    blocker_rule_ids: Vec<String>,
}

#[derive(Serialize)]
struct CompactR9 {
    items: Vec<CompactR9Item>,
    r9_total_count: usize,
    r9_returned_count: usize,
    r9_truncated: bool,
}

#[derive(Serialize)]
struct CompactR9Item {
    rule_id: String,
    title: String,
    severity: &'static str,
    rule_class: &'static str,
    message: String,
    remediation: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    card: Option<RuleCard>,
    labels: Vec<gtfs_core::R9Label>,
    priority_score: f64,
    score_delta: f64,
    pub_score_delta: f64,
    affected_instance_count: u32,
    realized_dependent_count: u32,
    base_effort: u8,
    fix_effort: f64,
    #[serde(skip_serializing_if = "Option::is_none")]
    samples: Option<Vec<CompactR9Sample>>,
}

#[derive(Serialize)]
struct CompactR9Sample {
    entity_type: gtfs_core::EntityType,
    entity_id: Option<String>,
    file: Option<String>,
    line: Option<u64>,
    field: Option<String>,
    observed_value: Option<String>,
    expected_value: Option<String>,
}

#[derive(Serialize)]
struct NoticeCounts {
    total: usize,
    #[serde(rename = "CRITICAL")]
    critical: usize,
    #[serde(rename = "HIGH")]
    high: usize,
    #[serde(rename = "MEDIUM")]
    medium: usize,
    #[serde(rename = "LOW")]
    low: usize,
    #[serde(rename = "INFO")]
    info: usize,
}

#[derive(Serialize)]
struct FilterMeta {
    applied: Vec<String>,
    note: &'static str,
}

/// The website labels the scores of an incomplete run the same way (`domain.score_incomplete_warn`).
const SCORE_NOTE: &str =
    "incomplete validation: skipped checks cannot lower the scores, so they are not comparable with other feeds";

const FILTER_NOTE: &str =
    "notices and reports r2-r9 are filtered; r1 publishability and r5 scores describe the whole feed";

fn filter_meta(filters: &Filters) -> Option<FilterMeta> {
    if filters.is_empty() {
        return None;
    }
    Some(FilterMeta {
        applied: filters.describe(),
        note: FILTER_NOTE,
    })
}

fn write_json_result(
    result: &ValidateResult,
    filters: &Filters,
    pretty: bool,
    path: Option<&Path>,
) -> Result<(), String> {
    fn write_payload<W: Write>(
        writer: &mut W,
        result: &ValidateResult,
        filters: &Filters,
        pretty: bool,
    ) -> Result<(), String> {
        match result {
            ValidateResult::Fatal(err) => {
                let payload = JsonFatal {
                    status: "fatal",
                    schema_version: JSON_SCHEMA_VERSION,
                    engine_version: env!("CARGO_PKG_VERSION"),
                    engine_commit: provenance::COMMIT,
                    code: &err.code,
                    message: &err.message,
                    params: &err.params,
                };
                if pretty {
                    serde_json::to_writer_pretty(writer, &payload)
                } else {
                    serde_json::to_writer(writer, &payload)
                }
            }
            ValidateResult::Ok(vr) => {
                let payload = JsonOk {
                    status: if vr.status == ValidationStatus::Partial {
                        "partial"
                    } else {
                        "ok"
                    },
                    schema_version: JSON_SCHEMA_VERSION,
                    engine_version: env!("CARGO_PKG_VERSION"),
                    engine_commit: provenance::COMMIT,
                    filtered: filter_meta(filters),
                    result: vr,
                };
                if pretty {
                    serde_json::to_writer_pretty(writer, &payload)
                } else {
                    serde_json::to_writer(writer, &payload)
                }
            }
        }
        .map_err(|err| format!("failed to serialize result as JSON: {err}"))
    }

    match path {
        Some(path) => {
            let file = std::fs::File::create(path)
                .map_err(|err| format!("failed to write '{}': {err}", path.display()))?;
            let mut writer = std::io::BufWriter::new(file);
            write_payload(&mut writer, result, filters, pretty)?;
            writer
                .flush()
                .map_err(|err| format!("failed to write '{}': {err}", path.display()))
        }
        None => {
            let stdout = std::io::stdout();
            let mut writer = std::io::BufWriter::new(stdout.lock());
            write_payload(&mut writer, result, filters, pretty)?;
            writer
                .flush()
                .map_err(|err| format!("failed to write JSON to stdout: {err}"))
        }
    }
}

fn render_compact_json(
    result: &ValidateResult,
    config: &ValidatorConfig,
    today: u32,
    lang: LangArg,
    pretty: bool,
    samples: Option<u32>,
) -> Result<String, String> {
    match result {
        ValidateResult::Fatal(err) => {
            let payload = JsonFatal {
                status: "fatal",
                schema_version: JSON_SCHEMA_VERSION,
                engine_version: env!("CARGO_PKG_VERSION"),
                engine_commit: provenance::COMMIT,
                code: &err.code,
                message: &err.message,
                params: &err.params,
            };
            serialize(&payload, pretty).map_err(|err| format!("failed to serialize compact result as JSON: {err}"))
        }
        ValidateResult::Ok(vr) => {
            let reports = compact_reports(vr, lang.into(), samples)?;
            let mut effective_config = serde_json::to_value(config)
                .map_err(|err| format!("failed to serialize effective config: {err}"))?;
            if let Some(object) = effective_config.as_object_mut() {
                // source_url may contain signed credentials and is never emitted.
                object.remove("source_url");
            }

            let payload = CompactJsonOk {
                status: if vr.status == ValidationStatus::Partial {
                    "partial"
                } else {
                    "ok"
                },
                schema_version: JSON_SCHEMA_VERSION,
                engine: "gtfs-analyzer",
                engine_version: env!("CARGO_PKG_VERSION").to_owned(),
                engine_commit: provenance::COMMIT,
                validation_date: today,
                partial: vr.partial.clone(),
                analysis: CompactAnalysis {
                    today,
                    lang: lang_name(lang),
                    input_mode: if config.source_url.is_some() { "url" } else { "file" },
                    source_url_provided: config.source_url.is_some(),
                    effective_config,
                },
                reports,
                metrics: vr.metrics.clone(),
                notice_counts: notice_counts(&vr.notices),
                triggered_rule_count: vr
                    .notices
                    .iter()
                    .map(|notice| notice.rule_id.as_str())
                    .collect::<BTreeSet<_>>()
                    .len(),
            };
            serialize(&payload, pretty)
                .map_err(|err| format!("failed to serialize compact result as JSON: {err}"))
        }
    }
}

fn compact_reports(
    vr: &ValidationResult,
    lang: gtfs_core::i18n::Lang,
    samples: Option<u32>,
) -> Result<CompactReports, String> {
    let notice_by_id: BTreeMap<&str, &Notice> = vr
        .notices
        .iter()
        .map(|notice| (notice.id.as_str(), notice))
        .collect();

    let mut blocker_rule_ids = BTreeSet::new();
    for notice_id in &vr.reports.r1.blocker_notice_ids {
        let Some(notice) = notice_by_id.get(notice_id.as_str()) else {
            return Err(format!(
                "compact blocker projection failed: unresolved blocker notice id '{notice_id}'"
            ));
        };
        blocker_rule_ids.insert(notice.rule_id.clone());
    }

    let translator = Translator::new(lang)
        .map_err(|err| format!("failed to load compact result translator: {err}"))?;
    // Turkish messages are emitted natively for concrete notices, but there is no
    // Turkish message/remediation dictionary because they have no context-free
    // templates yet (issue #201). Keep the compact rule-level contract populated by
    // using the canonical English catalog for that one case.
    let english_catalog = if lang == gtfs_core::i18n::Lang::Tr {
        Translator::new(gtfs_core::i18n::Lang::En)
            .map_err(|err| format!("failed to load compact English catalog: {err}"))?
    } else {
        None
    };
    let catalog = english_catalog.as_ref().or(translator.as_ref());
    let cards = RuleCards::new(lang)
        .map_err(|err| format!("failed to load compact planner cards: {err}"))?;
    let items = vr
        .reports
        .r9
        .items
        .iter()
        .map(|item| {
            let rule = RULES
                .iter()
                .find(|rule| rule.id == item.rule_id)
                .ok_or_else(|| format!("compact R9 projection failed: unknown rule id '{}'", item.rule_id))?;
            let title = translator
                .as_ref()
                .map(|translator| translator.rule_title(rule.id, rule.title))
                .unwrap_or(rule.title)
                .to_owned();
            let message = catalog
                .and_then(|catalog| catalog.rule_message(rule.id))
                .unwrap_or("")
                .to_owned();
            let remediation = catalog
                .and_then(|catalog| catalog.rule_remediation(rule.id))
                .unwrap_or("")
                .to_owned();
            let samples = samples
                .map(|limit| {
                    item.notice_ids
                        .iter()
                        .take(limit as usize)
                        .map(|notice_id| {
                            let notice = notice_by_id.get(notice_id.as_str()).ok_or_else(|| {
                                format!(
                                    "compact R9 projection failed: unresolved sample notice id '{notice_id}'"
                                )
                            })?;
                            Ok(CompactR9Sample {
                                entity_type: notice.entity_type,
                                entity_id: notice.entity_id.clone(),
                                file: notice.file.clone(),
                                line: notice.line,
                                field: notice.field.clone(),
                                observed_value: notice.observed_value.clone(),
                                expected_value: notice.expected_value.clone(),
                            })
                        })
                        .collect::<Result<Vec<_>, String>>()
                })
                .transpose()?;
            Ok(CompactR9Item {
                rule_id: item.rule_id.clone(),
                title,
                severity: severity_str(rule.severity),
                rule_class: class_str(rule.rule_class),
                message,
                remediation,
                card: cards.get(rule.id),
                labels: item.labels.clone(),
                priority_score: item.priority_score,
                score_delta: item.score_delta,
                pub_score_delta: item.pub_score_delta,
                affected_instance_count: item.affected_instance_count,
                realized_dependent_count: item.realized_dependent_count,
                base_effort: item.base_effort,
                fix_effort: item.fix_effort,
                samples,
            })
        })
        .collect::<Result<Vec<_>, String>>()?;

    Ok(CompactReports {
        r1: CompactR1 {
            publishable: vr.reports.r1.publishable,
            coverage_complete: vr.reports.r1.coverage_complete,
            blocker_notice_count: vr.reports.r1.blocker_notice_ids.len(),
            blocker_rule_ids: blocker_rule_ids.into_iter().collect(),
        },
        r5: vr.reports.r5.clone(),
        r9: CompactR9 {
            r9_total_count: items.len(),
            r9_returned_count: items.len(),
            r9_truncated: false,
            items,
        },
    })
}

fn notice_counts(notices: &[Notice]) -> NoticeCounts {
    let mut counts = NoticeCounts {
        total: notices.len(),
        critical: 0,
        high: 0,
        medium: 0,
        low: 0,
        info: 0,
    };
    for notice in notices {
        match notice.severity {
            Severity::Kritik => counts.critical += 1,
            Severity::Yuksek => counts.high += 1,
            Severity::Orta => counts.medium += 1,
            Severity::Dusuk => counts.low += 1,
            Severity::Bilgi => counts.info += 1,
        }
    }
    counts
}

fn lang_name(lang: LangArg) -> &'static str {
    match lang {
        LangArg::Tr => "tr",
        LangArg::En => "en",
        LangArg::Ja => "ja",
        LangArg::Fr => "fr",
        LangArg::Es => "es",
    }
}

fn serialize<T: Serialize>(value: &T, pretty: bool) -> Result<String, serde_json::Error> {
    if pretty {
        serde_json::to_string_pretty(value)
    } else {
        serde_json::to_string(value)
    }
}

fn render_summary(result: &ValidateResult, filters: &Filters) -> String {
    let mut out = String::new();
    match result {
        ValidateResult::Fatal(err) => {
            out.push_str("status: FATAL\n");
            out.push_str(&format!("fatal_code: {:?}\n", err.code));
            out.push_str(&format!("fatal_message: {}\n", err.message));
        }
        ValidateResult::Ok(vr) => {
            out.push_str(if vr.status == ValidationStatus::Partial {
                "status: PARTIAL\n"
            } else {
                "status: OK\n"
            });
            if let Some(partial) = &vr.partial {
                out.push_str(&format!(
                    "partial_root_errors: {}\n",
                    partial.root_structural_errors.len()
                ));
                out.push_str(&format!(
                    "partial_unavailable_files: {}\n",
                    partial.unavailable_files.len()
                ));
                out.push_str(&format!(
                    "partial_skipped_stages: {}\n",
                    partial.skipped_stages.len()
                ));
                out.push_str(&format!(
                    "partial_skipped_checks: {}\n",
                    partial.skipped_checks.len()
                ));
            }
            out.push_str(&format!("notices: {}\n", vr.notices.len()));
            if !filters.is_empty() {
                out.push_str(&format!("filter: {}\n", filters.describe().join(" ")));
                out.push_str(&format!("filter_note: {FILTER_NOTE}\n"));
            }
            out.push_str(&format!("publishable: {}\n", vr.reports.r1.publishable));
            if !vr.reports.r1.coverage_complete {
                out.push_str(&format!("score_note: {SCORE_NOTE}\n"));
            }
            out.push_str(&format!("score: {:.1}\n", vr.reports.r5.score));
            out.push_str(&format!("pub_score: {:.1}\n", vr.reports.r5.pub_score));
            out.push_str(&format!("spec_score: {:.1}\n", vr.reports.r5.spec_score));
            out.push_str(&format!(
                "interop_score: {:.1}\n",
                vr.reports.r5.interop_score
            ));
            out.push_str(&format!(
                "quality_score: {:.1}\n",
                vr.reports.r5.quality_score
            ));
            out.push_str(&format!(
                "analytics_score: {:.1}\n",
                vr.reports.r5.analytics_score
            ));
        }
    }
    out
}

fn write_output(text: &str, path: Option<&Path>) -> Result<(), String> {
    match path {
        Some(path) => std::fs::write(path, text)
            .map_err(|err| format!("failed to write '{}': {err}", path.display())),
        None => {
            print!("{text}");
            Ok(())
        }
    }
}

/// `0` clean · `1` findings or partial · `2` fatal or CLI error.
///
/// Without `--fail-on*` any notice yields 1 (historical behaviour). With them,
/// only a matching notice does — the rest are reported but do not fail the run.
fn exit_code(
    result: &ValidateResult,
    fail_on: Option<Severity>,
    fail_on_class: &[RuleClass],
) -> ExitCode {
    let vr = match result {
        ValidateResult::Fatal(_) => return ExitCode::from(2),
        ValidateResult::Ok(vr) => vr,
    };

    if vr.status == ValidationStatus::Partial {
        return ExitCode::from(1);
    }

    if fail_on.is_none() && fail_on_class.is_empty() {
        return if vr.notices.is_empty() {
            ExitCode::SUCCESS
        } else {
            ExitCode::from(1)
        };
    }

    let hit = vr.notices.iter().any(|notice| {
        fail_on.is_some_and(|floor| notice.severity <= floor)
            || fail_on_class.contains(&notice.rule_class)
    });
    if hit {
        ExitCode::from(1)
    } else {
        ExitCode::SUCCESS
    }
}

// ── rules ─────────────────────────────────────────────────────────────────────

#[derive(Serialize)]
struct RuleRow<'a> {
    id: &'static str,
    severity: &'static str,
    class: &'static str,
    authority_source: &'static str,
    base_effort: u8,
    blocks: &'static [&'static str],
    title: &'a str,
    message: String,
    remediation: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    card: Option<RuleCard>,
}

fn run_rules(args: RulesArgs) -> ExitCode {
    let severity: Option<Severity> = args.severity.map(Into::into);
    let min_severity: Option<Severity> = args.min_severity.map(Into::into);
    let classes: Vec<RuleClass> = args.class.iter().copied().map(Into::into).collect();

    let translator = match Translator::new(args.lang.into()) {
        Ok(translator) => translator,
        Err(err) => return cli_error(err),
    };
    let english_catalog = if translator.is_none() {
        match Translator::new(gtfs_core::i18n::Lang::En) {
            Ok(catalog) => catalog,
            Err(err) => return cli_error(err),
        }
    } else {
        None
    };
    let catalog = english_catalog.as_ref().or(translator.as_ref());
    let cards = match RuleCards::new(args.lang.into()) {
        Ok(cards) => cards,
        Err(err) => return cli_error(err),
    };

    let rows: Vec<RuleRow> = RULES
        .iter()
        .filter(|meta| {
            args.rule.as_deref().is_none_or(|id| meta.id == id)
                && severity.is_none_or(|wanted| meta.severity == wanted)
                && min_severity.is_none_or(|floor| meta.severity <= floor)
                && (classes.is_empty() || classes.contains(&meta.rule_class))
        })
        .map(|meta| RuleRow {
            id: meta.id,
            severity: severity_str(meta.severity),
            class: class_str(meta.rule_class),
            authority_source: authority_str(meta.authority_source()),
            base_effort: meta.base_effort,
            blocks: meta.blocks,
            title: match &translator {
                Some(translator) => translator.rule_title(meta.id, meta.title),
                None => meta.title,
            },
            message: catalog
                .and_then(|catalog| catalog.rule_message(meta.id))
                .unwrap_or("")
                .to_owned(),
            remediation: catalog
                .and_then(|catalog| catalog.rule_remediation(meta.id))
                .unwrap_or("")
                .to_owned(),
            card: cards.get(meta.id),
        })
        .collect();

    if let Some(id) = &args.rule {
        if rows.is_empty() {
            return cli_error(format!("unknown rule id '{id}'"));
        }
    }

    let rendered = if args.json {
        match serialize(&rows, args.pretty) {
            Ok(json) => format!("{json}\n"),
            Err(err) => return cli_error(format!("failed to serialize rules as JSON: {err}")),
        }
    } else {
        render_rules_table(&rows)
    };

    if let Err(err) = write_output(&rendered, args.output.as_deref()) {
        return cli_error(err);
    }

    ExitCode::SUCCESS
}

fn render_rules_table(rows: &[RuleRow]) -> String {
    let mut out = String::new();
    for row in rows {
        out.push_str(&format!(
            "{:<10} {:<8} {:<9} {:<22} {}\n",
            row.id, row.severity, row.class, row.authority_source, row.title
        ));
    }
    out.push_str(&format!("\n{} rules\n", rows.len()));
    out
}

// ── shared ────────────────────────────────────────────────────────────────────

fn cli_error(message: String) -> ExitCode {
    eprintln!("error: {message}");
    ExitCode::from(2)
}

fn suppress_pipeline_timing_by_default() {
    if std::env::var_os("GTFS_CLI_TIMING").is_none() && std::env::var_os("GTFS_QUIET").is_none() {
        std::env::set_var("GTFS_QUIET", "1");
    }
}

fn parse_today(raw: &str) -> Result<u32, String> {
    if raw.len() != 8 || !raw.bytes().all(|b| b.is_ascii_digit()) {
        return Err("expected YYYYMMDD, for example 20260710".to_string());
    }

    let year: i32 = raw[0..4].parse().map_err(|_| "invalid year".to_string())?;
    let month: u32 = raw[4..6].parse().map_err(|_| "invalid month".to_string())?;
    let day: u32 = raw[6..8].parse().map_err(|_| "invalid day".to_string())?;
    chrono::NaiveDate::from_ymd_opt(year, month, day)
        .ok_or_else(|| "invalid calendar date".to_string())?;

    raw.parse()
        .map_err(|_| "invalid YYYYMMDD value".to_string())
}

fn today_yyyymmdd() -> u32 {
    let now = Local::now();
    (now.year() as u32) * 10_000 + now.month() * 100 + now.day()
}
