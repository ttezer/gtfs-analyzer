export type Severity = 'CRITICAL' | 'HIGH' | 'MEDIUM' | 'LOW' | 'INFO';
export type RuleClass = 'SPEC' | 'INTEROP' | 'QUALITY' | 'ANALYTICS';
export type EntityType =
  | 'Feed' | 'File' | 'Agency' | 'Stop' | 'Route' | 'Trip'
  | 'Shape' | 'Service' | 'Fare' | 'Transfer' | 'Pathway'
  | 'Level' | 'Translation' | 'Attribution' | 'Row';
export type ReportId = 'R1' | 'R2' | 'R3' | 'R4' | 'R5' | 'R7' | 'R8' | 'R9';
export type R9Label =
  | 'blocker' | 'interop' | 'propagation' | 'quick-win'
  | 'quality' | 'widespread' | 'analytics' | 'hard' | 'single' | 'high-impact';
export type FatalCode =
  | 'ZipUnreadable' | 'Utf8Critical' | 'NoRequiredFiles'
  | 'CsvMalformed' | 'DecompressionLimit' | 'ResourceLimit' | 'InvalidInput';

export interface Notice {
  id: string;
  rule_id: string;
  severity: Severity;
  rule_class: RuleClass;
  entity_type: EntityType;
  entity_id: string | null;
  scope_key: string | null;
  file: string | null;
  line: number | null;
  field: string | null;
  observed_value: string | null;
  expected_value: string | null;
  details: Record<string, string> | null;
  title: string;
  message: string;
  remediation: string;
  blocks: string[];
  base_effort: number;
  service_id?: string | null;
}

export interface ReportItem {
  notice_id: string;
  report_id: ReportId;
  display_label: string;
  is_primary: boolean;
}

export interface R1Report {
  publishable: boolean;
  coverage_complete: boolean;
  blocker_notice_ids: string[];
}
export interface R2Report { items: ReportItem[]; }
export interface R3Report { items: ReportItem[]; }
export interface R4Report { items: ReportItem[]; }
export interface R5Report {
  score: number;
  pub_score: number;
  spec_score: number;
  interop_score: number;
  quality_score: number;
  analytics_score: number;
}
export interface R7Report { items: ReportItem[]; }
export interface R8Report { items: ReportItem[]; }
export interface R9Item {
  rule_id: string;
  labels: R9Label[];
  priority_score: number;
  score_delta: number;
  pub_score_delta: number;
  affected_instance_count: number;
  realized_dependent_count: number;
  base_effort: number;
  fix_effort: number;
  notice_ids: string[];
}
export interface R9Report { items: R9Item[]; }

export interface ReportSet {
  r1: R1Report;
  r2: R2Report;
  r3: R3Report;
  r4: R4Report;
  r5: R5Report;
  r7: R7Report;
  r8: R8Report;
  r9: R9Report;
}

export interface FileInfo {
  name: string;
  rows: number;
  bytes: number;
}

export interface HeadwayCoverage {
  route_direction_profiles: number;
  pattern_profiles: number;
  merged_departure_rows: number;
  largest_merged_departures: number;
  opr_001_skipped_profiles: number;
  opr_001_skipped_days: number;
  opr_003_skipped_pattern_profiles: number;
  opr_001_window_profiles: number;
  opr_003_window_pattern_profiles: number;
  opr_005_evaluated_profiles: number;
  opr_005_skipped_profiles: number;
  opr_005_mixed_skipped_profiles: number;
  opr_005_frequency_profiles: number;
  opr_005_skipped_days: number;
  opr_005_merged_departure_rows: number;
  opr_005_largest_merged_departures: number;
}

export interface FeedMetrics {
  stop_count: number;
  route_count: number;
  trip_count: number;
  shape_count: number;
  active_service_days: number;
  avg_daily_trips: number;
  /** Calendar profiles omitted from timetable checks because they include frequency templates. */
  headway_coverage?: HeadwayCoverage;
  feed_start_date: number | null;
  feed_end_date: number | null;
  service_start_date: number | null;
  service_end_date: number | null;
  spec_notice_count: number;
  interop_notice_count: number;
  quality_notice_count: number;
  analytics_notice_count: number;
  overall_score: number;
  coverage_complete?: boolean;
  file_stats: FileInfo[];
  is_gtfs_jp?: boolean;
  /** Selected validation profile; this does not infer the feed's official v3/v4 version. */
  gtfs_jp_profile?: 'auto' | 'v3' | 'v4' | string | null;
}

export interface NameIndex {
  stops: Record<string, string>;
  routes: Record<string, string>;
  trips: Record<string, string>;
  trip_routes: Record<string, string>;
  trip_directions: Record<string, string>;
  stop_coords: Record<string, [number, number]>;
  trip_first_dep: Record<string, string>;
  shape_routes: Record<string, [string, string][]>;
  shape_coords: Record<string, [number, number][]>;
  trip_shapes: Record<string, string>;
  trip_stops: Record<string, string[]>;
  trip_stop_sequences?: Record<string, number[]>;
  shape_trips: Record<string, string>;
  route_shapes: Record<string, string[]>;
  /** route_id → [route_color, route_text_color], six hex digits without `#`; the text color may be empty. */
  route_colors?: Record<string, [string, string]>;
  /** service_id → [Mon..Sun mask, start YYYYMMDD, end YYYYMMDD, number of calendar_dates exceptions]. */
  service_days?: Record<string, [string, string, string, string]>;
  /** route_id → route_long_name, where it differs from the name in `routes`. */
  route_long_names?: Record<string, string>;
  /** stop_id → stop_code, non-empty values only. */
  stop_codes?: Record<string, string>;
  map_data_deferred: boolean;
}

export interface PartialReport {
  root_structural_errors: string[];
  unavailable_files: string[];
  skipped_stages: string[];
  skipped_checks?: string[];
  /** Files read only in part: rows after the cut were not validated. Absent when there are none (additive field). */
  incomplete_files?: string[];
}

export interface ValidationResult {
  validation_status?: 'COMPLETE' | 'PARTIAL';
  partial?: PartialReport;
  notices: Notice[];
  reports: ReportSet;
  metrics: FeedMetrics;
  name_index: NameIndex;
  capped_totals: Record<string, number>;
  /** Kural × agency dökümü (#2201). Eklemeli alan: eski motor sürümleri taşımaz. */
  agency_breakdown?: AgencyBreakdown;
  /** Ajans/yayıncı künyesi. Eklemeli alan: eski motor sürümleri taşımaz. */
  feed_summary?: FeedSummary;
  /** The "today" (YYYYMMDD) date rules were evaluated against. Additive: older engines omit it. */
  validation_date?: number;
  /** IANA zone `validation_date` was derived in (feed agency_timezone); absent when the date was fixed or fell back to the local date. */
  validation_timezone?: string;
}

export interface FatalError {
  code: FatalCode;
  message: string;
  /** Optional engine diagnostic retained separately from the stable public message. */
  detail?: string;
}

export type EngineResult =
  | { Ok: ValidationResult }
  | { Fatal: FatalError };

export type Today = number | `${number}-${number}-${number}` | `${number}${number}${number}${number}${number}${number}${number}${number}`;

/** Explicit GTFS-JP validation scope; this never claims the feed's official version. */
export type GtfsJpProfile = 'auto' | 'v3' | 'v4';

/** Calendar base/override relationship used by OPR_021/022/023. */
export interface CalendarOverrideRule {
  route_id: string;
  base_service_ids: string[];
  override_service_ids: string[];
  start_date: number;
  end_date: number;
}

/** All configuration keys accepted by the Rust/WASM engine. */
export interface ValidatorConfigDelta {
  source_url?: string | null;
  gtfs_jp_profile?: GtfsJpProfile;
  stop_name_best_practices?: boolean;
  max_speed_bus_kmh?: number;
  max_speed_tram_kmh?: number;
  max_speed_metro_kmh?: number;
  max_speed_rail_kmh?: number;
  max_speed_ferry_kmh?: number;
  max_speed_cablecar_kmh?: number;
  min_transfer_time_sec?: number;
  max_transfer_distance_m?: number;
  max_shape_jump_km?: number;
  max_shape_jump_km_rail?: number;
  stop_too_close_m?: number;
  stop_far_from_shape_m?: number;
  stop_far_from_shape_m_rail?: number;
  stop_far_from_parent_m?: number;
  feed_expiry_warning_days?: number;
  feed_info_expiry_warning_days?: number;
  service_gap_days?: number;
  big_gap_days?: number;
  upcoming_service_days?: number;
  max_trip_duration_hours?: number;
  max_trip_duration_hours_rail?: number;
  min_trip_duration_sec?: number;
  max_headway_warning_min?: number;
  max_headway_warning_min_rail?: number;
  service_day_window_hours_rail?: number;
  bunching_threshold_min?: number;
  rail_stop_distance_km?: number;
  max_trips_per_route?: number;
  duration_outlier_sigma?: number;
  headway_outlier_sigma?: number;
  service_day_start_hour?: number;
  max_calendar_future_years?: number;
  rural_route_ids?: string[];
  calendar_override_rules?: CalendarOverrideRule[];
  /** Rule IDs omitted from notices, scores, report views, and R9. */
  disabled_rule_ids?: string[];
  /** Rule IDs omitted only when the feed is detected as GTFS-JP. */
  disabled_rule_ids_gtfs_jp?: string[];
}

export interface ValidateOptions {
  /** Deterministic validation date: YYYYMMDD or YYYY-MM-DD. */
  today?: Today;
  /** Validator config delta; unknown keys are rejected by the engine. */
  config?: ValidatorConfigDelta;
}

export type EngineMode = 'wasm32-serial' | 'wasm32-threaded' | 'wasm64-serial';
export type ValidationStage = 'K1' | 'K2' | 'K3' | 'K4' | 'K5' | 'K6' | 'K7';

export interface ZipFileInfo {
  name: string;
  uncompressed_size: number;
}

export interface ValidationCallbacks {
  onFileList?: (files: ZipFileInfo[]) => void;
  onFileDone?: (file: FileInfo) => void;
  onStageDone?: (stage: ValidationStage, elapsedMs: number) => void;
}

export interface ValidatorCache {
  free(): void;
}

/** WASM engine contract used by ValidatorSession. The bundled engine is the default. */
export interface ValidatorEngine {
  readonly mode: EngineMode;
  initialize(): Promise<void>;
  listZipFiles(input: Uint8Array): ZipFileInfo[];
  prepare(
    input: Uint8Array,
    configDelta: string,
    onStage: (stage: ValidationStage, elapsedMs: number) => void,
    today: number,
  ): ValidatorCache;
  rerun(
    cache: ValidatorCache,
    configDelta: string,
    onStage: (stage: ValidationStage, elapsedMs: number) => void,
    today: number,
  ): unknown;
  getCachedFileStats(cache: ValidatorCache): FileInfo[];
  getShapeCoords(cache: ValidatorCache, shapeId: string): [number, number][];
}

export interface ValidatorSessionOptions extends ValidateOptions {
  /** Optional host-selected engine; omitted uses the bundled serial engine. */
  engine?: ValidatorEngine;
}

export interface SessionRunOptions {
  /** Validator config delta for this run. */
  config?: ValidatorConfigDelta;
  callbacks?: ValidationCallbacks;
}

export interface SessionResult {
  result: ValidationResult;
  files: ZipFileInfo[];
  fileStats: FileInfo[];
  engineMode: EngineMode;
}

export interface SdkVersion {
  sdk: string;
  engine: string;
}

/** `agency.txt` kaydı. Tek agency'li feed'de `agency_id` boş olabilir. */
export interface AgencyInfo {
  agency_id: string;
  agency_name: string;
  /** Route üzerinden bu agency'ye çözülen sefer sayısı. */
  trip_count: number;
  /** Sonuçtaki `notices` dizisinde bu agency'ye düşen notice indeksleri (WASM'da yalnız gösterilenler). */
  notice_indices: number[];
}

/** Bir agency kümesinin etkilediği kayıtlar (MobilityData gtfs-validator #2201). */
export interface AgencySetCount {
  /** Bugün her zaman tek eleman; paylaşılan varlıklar (stop/shape/service) gelince çoğalabilir. */
  agency_ids: string[];
  affected_entity_count: number;
  /** Kimliği ancak kenar boşluğu kırpılarak eşleşen (tek aday) kayıtlar. */
  trim_fallback_count: number;
}

/**
 * Bir kuralın sayımları. `finding_count`: rapora giren bulgu (cap öncesi);
 * `affected_entity_count`: özetlerin altındaki ham kayıtlar dahil; `displayed_sample_count`:
 * sonuçtaki `notices` içinde taşınan. `agency_sets` + `unattributed` + `unsupported` +
 * `not_applicable` toplamı `affected_entity_count`'tur.
 */
export interface RuleAgencyCounts {
  finding_count: number;
  affected_entity_count: number;
  displayed_sample_count: number;
  agency_sets: AgencySetCount[];
  unattributed: Record<string, number>;
  unsupported: number;
  not_applicable: number;
}

/** Kural × agency dökümü. Severity ve skoru etkilemez. `complete=false`: notice bütçesi aşıldı, sayımlar alt sınırdır. */
export interface AgencyBreakdown {
  complete: boolean;
  /** Feed sırasıyla agency'ler; `agency_sets` kimlikleri `agency_id` ile buraya bağlanır. */
  agencies: AgencyInfo[];
  rules: Record<string, RuleAgencyCounts>;
}

/** `agency.txt` iletişim alanları (kırpılmış; boş alanlar yok). */
export interface AgencyContact {
  agency_id?: string;
  agency_name: string;
  agency_url?: string;
  agency_timezone?: string;
  agency_lang?: string;
  agency_phone?: string;
  agency_email?: string;
  agency_fare_url?: string;
}

/** `feed_info.txt` ilk kaydının yayıncı alanları (tarihler `metrics`'te). */
export interface FeedInfoSummary {
  feed_publisher_name?: string;
  feed_publisher_url?: string;
  feed_lang?: string;
  feed_version?: string;
  feed_contact_email?: string;
  feed_contact_url?: string;
}

/** Ajans/yayıncı künyesi. `agencies` en fazla 100 kayıt; gerçek sayı `agency_count`. */
export interface FeedSummary {
  agency_count: number;
  agencies?: AgencyContact[];
  feed_info?: FeedInfoSummary;
}
