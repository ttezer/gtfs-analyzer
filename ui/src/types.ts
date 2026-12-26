/* Rust WASM JSON sözleşmesinin TypeScript karşılıkları.
 * Kaynak: crates/core/src/{enums,notice,reports,metrics,result}.rs
 * serde rename değerleri: Severity → İngilizce sabit kodlar, R9Label → snake_case.
 */

export type Severity   = 'CRITICAL' | 'HIGH' | 'MEDIUM' | 'LOW' | 'INFO';
export type RuleClass  = 'SPEC' | 'INTEROP' | 'QUALITY' | 'ANALYTICS';
export type EntityType =
  | 'Feed' | 'File' | 'Agency' | 'Stop' | 'Route' | 'Trip'
  | 'Shape' | 'Service' | 'Fare' | 'Transfer' | 'Pathway'
  | 'Level' | 'Translation' | 'Attribution' | 'Row';
export type DedupLevel = 'Feed' | 'File' | 'Entity' | 'Row' | 'Field';
export type FatalCode  =
  | 'ZipUnreadable' | 'Utf8Critical' | 'NoRequiredFiles'
  | 'CsvMalformed'  | 'DecompressionLimit' | 'ResourceLimit' | 'InvalidInput';
export type R9Label    =
  | 'blocker' | 'interop' | 'propagation' | 'quick-win'
  | 'quality' | 'widespread' | 'analytics' | 'hard' | 'single' | 'high-impact';
export type ReportId   = 'R1' | 'R2' | 'R3' | 'R4' | 'R5' | 'R7' | 'R8' | 'R9';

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
  /** Sefer-bazlı bulgularda çalışma takvimi (service_id); yoksa undefined. */
  service_id?: string | null;
}

export interface ReportItem {
  notice_id: string;
  report_id: ReportId;
  display_label: string;
  is_primary: boolean;
}

export interface R1Report {
  /** Blocker YOK **ve** kapsam tam. Eksik kapsamda `false` — bkz. #133. */
  publishable: boolean;
  /**
   * Yayın kararı için gereken kanıtın tamamı toplanabildi mi.
   * `false` ise zorunlu bir dosya okunamamıştır ve ona bağlı kurallar hiç koşmamıştır;
   * "bulgu yok" ifadesi "temiz" değil "bakamadık" anlamına gelir.
   */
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
  headway_coverage?: HeadwayCoverage;
  feed_start_date: number | null;     // feed_info validity window (YYYYMMDD)
  feed_end_date: number | null;
  service_start_date: number | null;  // actual service coverage range (YYYYMMDD)
  service_end_date: number | null;
  spec_notice_count: number;
  interop_notice_count: number;
  quality_notice_count: number;
  analytics_notice_count: number;
  overall_score: number;
  /**
   * Skor tam kapsamlı bir koşumdan mı geldi (#133).
   * `false` ise BAŞKA FEED'LERLE KIYASLANAMAZ: okunamayan dosyanın kuralları koşmadığı
   * için ceza üretemez ve skor yapay olarak YÜKSELİR.
   */
  coverage_complete?: boolean;
  file_stats: FileInfo[];
  /** Feed GTFS-JP (Japonya profili) mi — *_jp.txt dosyası varsa true. */
  is_gtfs_jp?: boolean;
  /** Analizde seçilen profil; feed'in resmî v3/v4 sürümünü otomatik olarak iddia etmez. */
  gtfs_jp_profile?: 'auto' | 'v3' | 'v4' | string | null;
}

export interface NameIndex {
  stops: Record<string, string>;                   // stop_id → stop_name
  routes: Record<string, string>;                  // route_id → short_name or long_name
  trips: Record<string, string>;                   // trip_id → trip_headsign
  trip_routes: Record<string, string>;             // trip_id → route_id
  trip_directions: Record<string, string>;          // trip_id → "0"/"1" (direction_id)
  stop_coords: Record<string, [number, number]>;    // stop_id → [lat, lon]
  trip_first_dep: Record<string, string>;           // trip_id → "HH:MM"
  shape_routes: Record<string, [string, string][]>; // shape_id → [[route_id, direction]]
  shape_coords: Record<string, [number, number][]>; // shape_id → [[lat, lon], ...] in order
  trip_shapes: Record<string, string>;              // trip_id → shape_id
  trip_stops: Record<string, string[]>;             // trip_id → [stop_id, ...] in order
  trip_stop_sequences?: Record<string, number[]>;   // trip_id → sequence aligned with trip_stops
  shape_trips: Record<string, string>;              // shape_id → first trip_id
  route_shapes: Record<string, string[]>;           // route_id → [shape_id, ...]
  route_colors?: Record<string, [string, string]>; // route_id → [route_color, route_text_color] (hex, no #; text color may be empty)
  service_days?: Record<string, [string, string, string, string]>; // service_id → [Mon..Sun day mask, start, end, exception count]
  route_long_names?: Record<string, string>;        // route_id → route_long_name (routes that also have a short name)
  stop_codes?: Record<string, string>;              // stop_id → stop_code (non-empty values)
  map_data_deferred: boolean;                        // large feed: shape geometry loaded on demand (shape_coords_of)
}

export interface ValidationResult {
  /** COMPLETE or PARTIAL; FATAL is represented by ValidateResult.Fatal. */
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

export interface PartialReport {
  root_structural_errors: string[];
  unavailable_files: string[];
  skipped_stages: string[];
  /** Girdisi okunamadığı için hiç çalıştırılamayan kontroller. Rust tarafı boşsa
   *  serialize etmez, bu yüzden opsiyonel. (UI tipi bu alanı taşımıyordu — #133'te eklendi.) */
  skipped_checks?: string[];
  /** Files read only in part. Rust omits it when empty. */
  incomplete_files?: string[];
}

export interface FatalError {
  code: FatalCode;
  message: string;
  /** Şablon parametreleri; `variant` anahtarı `{code}.{variant}` şablonunu seçer. */
  params?: Record<string, string>;
}

export type ValidateResult =
  | { Ok: ValidationResult }
  | { Fatal: FatalError };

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
