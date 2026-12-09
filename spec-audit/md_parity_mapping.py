"""Context-aware MobilityData -> GTFS Analyzer parity mappings.

MobilityData reports aggregate a notice code across files and fields.  A flat
``code -> rule ids`` map is therefore safe only for codes whose meaning is
already specific.  Generic codes are resolved from the sample notice context
before they are compared with Analyzer's rule counts.

The module intentionally contains no filesystem or network access.  It is
imported by :mod:`md_parity_audit` and by the CI drift check.
"""

import csv
from dataclasses import dataclass
from functools import lru_cache
from pathlib import Path
from typing import Any, Iterable


@dataclass(frozen=True)
class ContextMapping:
    """One candidate mapping for a specific MD notice context."""

    md_code: str
    analyzer_rules: tuple[str, ...]
    filename: tuple[str, ...] = ()
    fields: tuple[str, ...] = ()
    entities: tuple[str, ...] = ()
    value_range: tuple[int, int] | None = None
    label: str = ""

    @property
    def specificity(self) -> int:
        return sum(bool(x) for x in (self.filename, self.fields, self.entities, self.value_range))

    def matches(self, sample: dict[str, Any]) -> bool:
        filename = _filename(sample)
        field = _field(sample)
        entity = _entity(sample, filename)

        if self.filename and filename not in self.filename:
            return False
        if self.fields and field not in self.fields:
            return False
        if self.entities and entity not in self.entities:
            return False
        if self.value_range is not None:
            value = _integer_value(sample)
            if value is None or not (self.value_range[0] <= value <= self.value_range[1]):
                return False
        return True


@dataclass(frozen=True)
class MappingResult:
    """Resolved rule ids plus enough provenance for an auditable report."""

    analyzer_rules: tuple[str, ...]
    kind: str
    contexts: tuple[str, ...] = ()
    unresolved_samples: int = 0
    context_complete: bool = True

    @property
    def is_contextual(self) -> bool:
        return self.kind in {"context-dependent", "context-mixed"}


def _normalise(value: Any) -> str:
    return str(value or "").strip().lower()


# 🔴 MobilityData does not carry context under the SAME keys in every notice, and this bites
# silently: an unmatched key looks like "no context", the `_ctx` entry never triggers, and
# the code remains unmapped forever.
#
# Two major generic codes had therefore never received contextual mappings (#165):
#   `foreign_key_violation` → childFilename / childFieldName (+ parent* counterpart)
# Normalize both spellings before selecting a context mapping.
# Keep the original sample values available for audit output.
#   `duplicate_key`         → fieldName1 (the key-column LIST, comma-separated)
# Together they account for 9.3M notices in the corpus. `missing_required_field` (18 entries)
# and `unexpected_enum_value` (11 entries) were mappable because they use standard keys;
# these two had remained invisible.
def _filename(sample: dict[str, Any]) -> str:
    value = sample.get("filename", sample.get("fileName", sample.get("file")))
    if not value:
        # For an FK violation, the rule we measure lives in the file PROVIDING THE REFERENCE (child),
        # not the target file (parent): the `trips.txt::shape_id` missing-reference finding belongs
        # to TRP_004, not SHP_*.
        value = sample.get("childFilename", sample.get("child_filename"))
    return _normalise(value).rsplit("/", 1)[-1]


def _field(sample: dict[str, Any]) -> str:
    value = sample.get("fieldName", sample.get("field_name", sample.get("field")))
    if not value:
        # MobilityData <= 8.0.1 wrote `columnName` in `non_ascii_or_non_printable_char`; 9.0 renamed it
        # to `fieldName` like every other notice. Read both so 8.0.1 and 9.0.1 reports map the same.
        value = sample.get("columnName")
    if not value:
        value = sample.get("childFieldName", sample.get("child_field_name"))
    if not value:
        # `duplicate_key` gives ALL primary-key columns as one string
        # ("table_name,field_name,language,field_value"). A mapper expecting one field name
        # cannot see this; the first column is enough to identify the key owner.
        raw = sample.get("fieldName1", sample.get("field_name1"))
        if raw:
            value = str(raw).split(",", 1)[0]
    return _normalise(value)


def _entity(sample: dict[str, Any], filename: str) -> str:
    value = sample.get("entityType", sample.get("entity_type", sample.get("entity")))
    if value:
        return _normalise(value).replace("_", " ")
    stem = filename.removesuffix(".txt")
    return {
        "routes": "route",
        "trips": "trip",
        "transfers": "transfer",
        "fare_attributes": "fare",
        "rider_categories": "rider category",
        "pathways": "pathway",
        "shapes": "shape",
        "stops": "stop",
    }.get(stem, stem)


def _integer_value(sample: dict[str, Any]) -> int | None:
    value = sample.get("fieldValue", sample.get("field_value", sample.get("value")))
    try:
        # MD values are normally strings.  Do not accept floats such as 1.5 as
        # route_type values just because int(1.5) would otherwise be possible.
        text = str(value).strip()
        if not text or any(c in text for c in ".eE"):
            return None
        return int(text)
    except (TypeError, ValueError):
        return None


def _sample_notices(notice: dict[str, Any] | None) -> list[dict[str, Any]]:
    if not isinstance(notice, dict):
        return []
    samples = notice.get("sampleNotices", notice.get("sample_notices", []))
    return [sample for sample in samples if isinstance(sample, dict)]


def _total_notices(notice: dict[str, Any] | None) -> int | None:
    if not isinstance(notice, dict):
        return None
    value = notice.get("totalNotices", notice.get("total_notices"))
    try:
        total = int(value)
    except (TypeError, ValueError):
        return None
    return total if total >= 0 else None


def _ctx(
    code: str,
    *rules: str,
    filename: Iterable[str] = (),
    fields: Iterable[str] = (),
    entities: Iterable[str] = (),
    value_range: tuple[int, int] | None = None,
    label: str = "",
) -> ContextMapping:
    return ContextMapping(
        md_code=code,
        analyzer_rules=tuple(rules),
        filename=tuple(_normalise(x) for x in filename),
        fields=tuple(_normalise(x) for x in fields),
        entities=tuple(_normalise(x).replace("_", " ") for x in entities),
        value_range=value_range,
        label=label,
    )


# Generic MD notices.  Most specific entries must precede their file/field
# fallbacks; resolve_mapping() also chooses the highest specificity match.
CONTEXT_MAPPINGS: tuple[ContextMapping, ...] = (
    # unexpected_enum_value
    _ctx("unexpected_enum_value", "RTS_030", filename=("routes.txt",), fields=("route_type",), value_range=(100, 1799), label="routes.txt::route_type extended"),
    _ctx("unexpected_enum_value", "RTS_004", filename=("routes.txt",), fields=("route_type",), label="routes.txt::route_type core-invalid"),
    _ctx("unexpected_enum_value", "RTS_013", filename=("routes.txt",), fields=("continuous_pickup",), label="routes.txt::continuous_pickup"),
    _ctx("unexpected_enum_value", "RTS_018", filename=("routes.txt",), fields=("continuous_drop_off",), label="routes.txt::continuous_drop_off"),
    _ctx("unexpected_enum_value", "TRP_005", filename=("trips.txt",), fields=("direction_id",), label="trips.txt::direction_id"),
    _ctx("unexpected_enum_value", "TRP_006", filename=("trips.txt",), fields=("wheelchair_accessible",), label="trips.txt::wheelchair_accessible"),
    _ctx("unexpected_enum_value", "TRP_007", filename=("trips.txt",), fields=("bikes_allowed",), label="trips.txt::bikes_allowed"),
    _ctx("unexpected_enum_value", "TRP_032", filename=("trips.txt",), fields=("cars_allowed",), label="trips.txt::cars_allowed"),
    _ctx("unexpected_enum_value", "TRF_004", filename=("transfers.txt",), fields=("transfer_type",), label="transfers.txt::transfer_type"),
    _ctx("unexpected_enum_value", "FAR_005", filename=("fare_attributes.txt",), fields=("transfers",), label="fare_attributes.txt::transfers"),
    _ctx("unexpected_enum_value", "RCT_003", filename=("rider_categories.txt",), fields=("is_default_fare_category",), label="rider_categories.txt::is_default_fare_category"),
    # number_out_of_range
    # point_near_origin — Null Island. MD emits one code; we have two rules owning it by file.
    # A flat mapping made GEO_017 invisible: in tdg-80960, MD's 5 findings came from shapes.txt,
    # and our GEO_017 fired exactly 5 times, but the benchmark counted MISS because GEO_016=0.
    _ctx("point_near_origin", "GEO_016", filename=("stops.txt",), label="stops.txt Null Island"),
    _ctx("point_near_origin", "GEO_017", filename=("shapes.txt",), label="shapes.txt Null Island"),
    # #164: 14 of 16 `context_unresolved` rows. MobilityData emits these generic codes
    # WITH `filename` + `fieldName` — context WAS present in the report, but we had no entry
    # for that combination. All nine rules below fire on exactly the feeds MD reports;
    # the mapping was missing, not the rule.
    # ── #165 second wave: remaining contexts for generic codes ──────────────────
    # All are ENUM/TYPE checks and MD emits one generic code. These are the missing fields
    # in the `unexpected_enum_value` / `invalid_integer` / `invalid_float` families;
    # map the FIELD, not the rule name.
    _ctx("unexpected_enum_value", "CLD_003", filename=("calendar_dates.txt",), fields=("exception_type",), label="calendar_dates.txt::exception_type"),
    _ctx("unexpected_enum_value", "STP_008", filename=("stops.txt",), fields=("location_type",), label="stops.txt::location_type"),
    _ctx("unexpected_enum_value", "STP_013", filename=("stops.txt",), fields=("wheelchair_boarding",), label="stops.txt::wheelchair_boarding"),
    _ctx("unexpected_enum_value", "STM_009", filename=("stop_times.txt",), fields=("pickup_type",), label="stop_times.txt::pickup_type"),
    _ctx("unexpected_enum_value", "STM_010", filename=("stop_times.txt",), fields=("drop_off_type",), label="stop_times.txt::drop_off_type"),
    _ctx("unexpected_enum_value", "STM_022", filename=("stop_times.txt",), fields=("timepoint",), label="stop_times.txt::timepoint"),
    _ctx("unexpected_enum_value", "STM_018", filename=("stop_times.txt",), fields=("continuous_pickup",), label="stop_times.txt::continuous_pickup"),
    _ctx("unexpected_enum_value", "STM_019", filename=("stop_times.txt",), fields=("continuous_drop_off",), label="stop_times.txt::continuous_drop_off"),
    _ctx("unexpected_enum_value", "FRQ_007", filename=("frequencies.txt",), fields=("exact_times",), label="frequencies.txt::exact_times"),
    _ctx("unexpected_enum_value", "FTR_001", filename=("fare_transfer_rules.txt",), fields=("fare_transfer_type",), label="fare_transfer_rules.txt::fare_transfer_type"),
    _ctx("invalid_integer", "STM_005", filename=("stop_times.txt",), fields=("stop_sequence",), label="stop_times.txt::stop_sequence"),
    _ctx("invalid_integer", "SHP_004", filename=("shapes.txt",), fields=("shape_pt_sequence",), label="shapes.txt::shape_pt_sequence"),
    _ctx("invalid_integer", "FAR_006", filename=("fare_attributes.txt",), fields=("transfer_duration",), label="fare_attributes.txt::transfer_duration"),
    _ctx("invalid_float", "STP_004", filename=("stops.txt",), fields=("stop_lat",), label="stops.txt::stop_lat"),
    # 🔑 ASYMMETRY: `stop_lat` has TWO rules (STP_004 non-numeric · STP_003 out of range),
    # while `stop_lon` has ONE rule (STP_005) covering both — its title already says
    # "invalid OR out of range". It had been mapped only to `number_out_of_range`,
    # making numeric comparison meaningless for feeds with comma decimals:
    # `tfs-70`'te MD 11 `number_out_of_range` + 88.657 `invalid_float` raporlarken
    # all 7,844 of our STP_005 findings were compared with 11 (#167, ratio 713×).
    # Nearly all of the feed's 7,843 stops had `stop_lon` written as "-99,1056".
    _ctx("invalid_float", "STP_005", filename=("stops.txt",), fields=("stop_lon",), label="stops.txt::stop_lon"),
    _ctx("missing_required_field", "STP_002", filename=("stops.txt",), fields=("stop_id",), label="stops.txt::stop_id"),
    _ctx("missing_required_field", "FAR_003", filename=("fare_attributes.txt",), fields=("currency_type",), label="fare_attributes.txt::currency_type"),
    # 2026-11-13: two contexts that fell to `context_unresolved` and showed as MD-only although we
    # report them. mdb-1078 row 2061183: empty trip_id and stop_sequence in stop_times.txt.
    _ctx("missing_required_field", "STM_046", filename=("stop_times.txt",), fields=("trip_id",), label="stop_times.txt::trip_id"),
    _ctx("missing_required_field", "STM_005", filename=("stop_times.txt",), fields=("stop_sequence",), label="stop_times.txt::stop_sequence"),
    _ctx("invalid_email", "AGN_009", filename=("agency.txt",), fields=("agency_email",), label="agency.txt::agency_email"),
    # 🔴 MISSING CONTEXT (run 17, 2026-09-12): once ONE context is recorded for a code, static
    # mapping is disabled and EVERY unrecorded context becomes `context_unresolved`. Two codes
    # were unresolved for exactly this reason; in both cases we report the finding with the
    # EXACT VALUE reported by MD.
    #   `mdb-1118`: feed_contact_email = "http://www.xpressga.com/contact/" (URL in an email field)
    _ctx("invalid_email", "FIN_008", filename=("feed_info.txt",), fields=("feed_contact_email",), label="feed_info.txt::feed_contact_email"),
    _ctx("invalid_language_code", "FIN_004", filename=("feed_info.txt",), fields=("default_lang",), label="feed_info.txt::default_lang"),
    #   `tdg-81284`: agency_lang = "Europe/Paris" (time zone in a language field)
    _ctx("invalid_language_code", "AGN_006", filename=("agency.txt",), fields=("agency_lang",), label="agency.txt::agency_lang"),
    # empty_file — found as a TOOL DEFECT in corpus run 13 (#md_mapped_missing).
    # MD emits this code for EVERY empty file; the mapping had only a `stops.txt` context,
    # so `routes.txt`/`trips.txt`/`calendar.txt` examples were marked `unresolved` and produced
    # a false "MD 7 / A 0" on six feeds (ntd-60089 · tld-4456/4458/4461/4466/478).
    # Measurement: ARC_009 = 7 ↔ MD empty_file = 7 on those feeds, EXACTLY. The general match is ARC_009;
    # because STP_018 ("no stops at all") does not always fire when `stops.txt` is empty,
    # both rules remain candidates for that context.
    # 2026-08-31: the empty required file was delegated to ARC_035 (Kritik·Spec); MD continues
    # to emit one code, so the mapping keeps both rules as candidates.
    _ctx("empty_file", "ARC_009", "ARC_035", label="dosyada veri satırı yok"),
    _ctx("empty_file", "ARC_035", "STP_018", filename=("stops.txt",), label="stops.txt boş"),
    _ctx("foreign_key_violation", "XFL_015", filename=("attributions.txt",), label="attributions.txt referansları"),

    # ── foreign_key_violation ─    # ── foreign_key_violation ────────────────────────────────────────────────
    # MobilityData emits one code and carries context through `childFilename`/`childFieldName`;
    # we keep a separate rule for the file PROVIDING the reference. Most contexts below were
    # OBSERVED in the corpus (run-32197267205); sibling directions (`to_*` counterparts) were
    # added for structural completeness and marked in comments.
    _ctx("foreign_key_violation", "TRP_004", filename=("trips.txt",), fields=("shape_id",), label="trips.txt::shape_id"),
    _ctx("foreign_key_violation", "TRP_003", filename=("trips.txt",), fields=("service_id",), label="trips.txt::service_id"),
    _ctx("foreign_key_violation", "TRP_002", filename=("trips.txt",), fields=("route_id",), label="trips.txt::route_id"),
    _ctx("foreign_key_violation", "STM_001", filename=("stop_times.txt",), fields=("trip_id",), label="stop_times.txt::trip_id"),
    _ctx("foreign_key_violation", "STM_002", filename=("stop_times.txt",), fields=("stop_id",), label="stop_times.txt::stop_id"),
    # 2026-11-13: mdb-624 timeframes.txt points at service_ids that do not exist; TFR_002 reports
    # the same 7 rows MobilityData does, but the context was missing and the pair showed as MD-only.
    _ctx("foreign_key_violation", "TFR_002", filename=("timeframes.txt",), fields=("service_id",), label="timeframes.txt::service_id"),
    _ctx("foreign_key_violation", "BKR_017", "BKR_018", filename=("stop_times.txt",), fields=("pickup_booking_rule_id", "drop_off_booking_rule_id"), label="stop_times.txt::booking_rule_id"),
    _ctx("foreign_key_violation", "FRL_002", filename=("fare_rules.txt",), fields=("route_id",), label="fare_rules.txt::route_id"),
    _ctx("foreign_key_violation", "FRL_003", filename=("fare_rules.txt",), fields=("origin_id",), label="fare_rules.txt::origin_id"),
    _ctx("foreign_key_violation", "FRL_004", filename=("fare_rules.txt",), fields=("destination_id",), label="fare_rules.txt::destination_id"),
    _ctx("foreign_key_violation", "FRL_005", filename=("fare_rules.txt",), fields=("contains_id",), label="fare_rules.txt::contains_id"),
    _ctx("foreign_key_violation", "FRL_001", filename=("fare_rules.txt",), fields=("fare_id",), label="fare_rules.txt::fare_id"),
    _ctx("foreign_key_violation", "FLG_001", filename=("fare_leg_rules.txt",), fields=("fare_product_id",), label="fare_leg_rules.txt::fare_product_id"),
    _ctx("foreign_key_violation", "FLG_002", filename=("fare_leg_rules.txt",), fields=("network_id",), label="fare_leg_rules.txt::network_id"),
    _ctx("foreign_key_violation", "FLG_003", "FLG_004", filename=("fare_leg_rules.txt",), fields=("from_area_id", "to_area_id"), label="fare_leg_rules.txt::area_id"),
    _ctx("foreign_key_violation", "FTR_004", filename=("fare_transfer_rules.txt",), fields=("fare_product_id",), label="fare_transfer_rules.txt::fare_product_id"),
    _ctx("foreign_key_violation", "FPD_005", filename=("fare_products.txt",), fields=("rider_category_id",), label="fare_products.txt::rider_category_id"),
    _ctx("foreign_key_violation", "FAR_008", filename=("fare_attributes.txt",), fields=("agency_id",), label="fare_attributes.txt::agency_id"),
    _ctx("foreign_key_violation", "PTH_002", "PTH_003", filename=("pathways.txt",), fields=("from_stop_id", "to_stop_id"), label="pathways.txt::stop_id"),
    _ctx("foreign_key_violation", "TRF_003", filename=("transfers.txt",), fields=("from_stop_id", "to_stop_id"), label="transfers.txt::stop_id"),
    _ctx("foreign_key_violation", "TRF_008", "TRF_009", filename=("transfers.txt",), fields=("from_route_id", "to_route_id"), label="transfers.txt::route_id"),
    _ctx("foreign_key_violation", "FRQ_001", filename=("frequencies.txt",), fields=("trip_id",), label="frequencies.txt::trip_id"),
    _ctx("foreign_key_violation", "RTS_002", filename=("routes.txt",), fields=("agency_id",), label="routes.txt::agency_id"),
    _ctx("foreign_key_violation", "ATR_011", filename=("attributions.txt",), fields=("route_id",), label="attributions.txt::route_id"),
    _ctx("foreign_key_violation", "STP_009", filename=("stops.txt",), fields=("parent_station",), label="stops.txt::parent_station"),
    _ctx("foreign_key_violation", "SAR_001", "SAR_002", filename=("stop_areas.txt",), fields=("area_id", "stop_id"), label="stop_areas.txt"),

    # ── duplicate_key ────────────────────────────────────────────────────────
    # Context arrives in `fieldName1` and carries ALL key columns separated by commas;
    # the first column is enough to identify the owner. `DQ_021` owns Fares v2 / Flex files
    # with composite keys, while core tables with singular keys have their own rules —
    # both are listed when they overlap in the same file.
    _ctx("duplicate_key", "STP_001", "DQ_021", filename=("stops.txt",), fields=("stop_id",), label="stops.txt::stop_id"),
    _ctx("duplicate_key", "RTS_001", "DQ_021", filename=("routes.txt",), fields=("route_id",), label="routes.txt::route_id"),
    _ctx("duplicate_key", "TRP_001", "DQ_021", filename=("trips.txt",), fields=("trip_id",), label="trips.txt::trip_id"),
    _ctx("duplicate_key", "STM_032", filename=("stop_times.txt",), fields=("trip_id",), label="stop_times.txt::(trip_id, stop_sequence)"),
    _ctx("duplicate_key", "CAL_001", filename=("calendar.txt",), fields=("service_id",), label="calendar.txt::service_id"),
    _ctx("duplicate_key", "AGN_010", filename=("agency.txt",), fields=("agency_id",), label="agency.txt::agency_id"),
    _ctx("duplicate_key", "FAR_001", filename=("fare_attributes.txt",), fields=("fare_id",), label="fare_attributes.txt::fare_id"),
    # TRN_005 and TRN_006 measure the same phenomenon from two angles — the key is duplicated
    # (005) and the duplicate key carries a DIFFERENT value (006) — while MD reports both under
    # one `duplicate_key`. When two SEPARATE `_ctx` entries share the same context, the resolver
    # correctly returns `context-mixed`; both are listed in one entry.
    _ctx("duplicate_key", "TRN_005", "TRN_006", filename=("translations.txt",), fields=("table_name",), label="translations.txt::çeviri anahtarı"),
    # TRF_012 measures context-free rows, while TRF_016 measures trip/route-context rows; MD
    # emits them under one code (run 38363983999: mdb-2661 117=117, mdb-1078 12=12 in TRF_016).
    _ctx("duplicate_key", "TRF_012", "TRF_016", filename=("transfers.txt",), fields=("from_stop_id",), label="transfers.txt::(from_stop_id, to_stop_id[, trip/route])"),
    _ctx("duplicate_key", "SHP_008", filename=("shapes.txt",), fields=("shape_id",), label="shapes.txt::(shape_id, shape_pt_sequence)"),
    _ctx("duplicate_key", "FRQ_011", filename=("frequencies.txt",), fields=("trip_id",), label="frequencies.txt::(trip_id, start_time) — yinelenen dönem çakışmadır"),
    _ctx("duplicate_key", "DQ_021", filename=("fare_leg_rules.txt", "fare_transfer_rules.txt", "location_groups.txt", "fare_rules.txt", "calendar_dates.txt"), label="Fares v1/v2, Flex ve calendar_dates bileşik anahtarları (DQ_021 servis/dosya başına toplular)"),
    _ctx("invalid_time", "BKR_025", filename=("booking_rules.txt",), fields=("prior_notice_start_time", "prior_notice_last_time"), label="booking_rules.txt::prior_notice zamanları"),
    _ctx("invalid_float", "SHP_002", filename=("shapes.txt",), fields=("shape_pt_lat",), label="shapes.txt::shape_pt_lat"),
    _ctx("invalid_float", "SHP_003", filename=("shapes.txt",), fields=("shape_pt_lon",), label="shapes.txt::shape_pt_lon"),
    # shape_dist_traveled is a separate Spec rule. An invalid number and a negative/
    # out-of-range number can land under the same MD generic codes; ARC_021 appearing on the
    # same NUL row is a deliberate second signal: lexical file hygiene and field-type violation
    # are separate findings.
    _ctx("invalid_float", "SHP_021", filename=("shapes.txt",), fields=("shape_dist_traveled",), label="shapes.txt::shape_dist_traveled sayı değil"),
    _ctx("invalid_integer", "CAL_002", filename=("calendar.txt",), fields=("monday", "tuesday", "wednesday", "thursday", "friday", "saturday", "sunday"), label="calendar.txt::gün alanları"),
    _ctx("invalid_integer", "FAR_005", filename=("fare_attributes.txt",), fields=("transfers",), label="fare_attributes.txt::transfers"),
    _ctx("invalid_integer", "FAR_004", filename=("fare_attributes.txt",), fields=("payment_method",), label="fare_attributes.txt::payment_method"),
    _ctx("invalid_integer", "RTS_004", filename=("routes.txt",), fields=("route_type",), label="routes.txt::route_type"),
    # 2026-09-01 (corpus run 14): this produced the largest component of `md_mapped_under`.
    # `mdb-2727` writes "Added" instead of a number in the `exception_type` column. MD says
    # `invalid_integer` = 103,211; the mapping had only `routes.txt::route_type` (RTS_004 = 1,590),
    # leaving 101,621 unassigned and reported as a false UNDER. We ALREADY report those 101,621
    # as `CLD_003`: 1,590 + 101,621 = 103,211, EXACTLY.
    _ctx("invalid_integer", "CLD_003", filename=("calendar_dates.txt",), fields=("exception_type",), label="calendar_dates.txt::exception_type"),
    _ctx("invalid_integer", "STM_022", filename=("stop_times.txt",), fields=("timepoint",), label="stop_times.txt::timepoint"),
    _ctx("number_out_of_range", "STM_030", filename=("stop_times.txt",), fields=("shape_dist_traveled",), label="stop_times.txt::shape_dist_traveled negatif"),
    _ctx("number_out_of_range", "SHP_021", filename=("shapes.txt",), fields=("shape_dist_traveled",), label="shapes.txt::shape_dist_traveled negatif"),
    _ctx("missing_required_field", "CAL_025", filename=("calendar.txt",), fields=("monday", "tuesday", "wednesday", "thursday", "friday", "saturday", "sunday"), label="calendar.txt::gün alanı boş"),
    _ctx("number_out_of_range", "FAR_002", filename=("fare_attributes.txt",), fields=("price",), label="fare_attributes.txt::price negatif"),
    _ctx("number_out_of_range", "PTH_007", filename=("pathways.txt",), fields=("traversal_time",), label="pathways.txt::traversal_time"),
    _ctx("number_out_of_range", "SHP_002", filename=("shapes.txt",), fields=("shape_pt_lat",), label="shapes.txt::shape_pt_lat"),
    _ctx("number_out_of_range", "SHP_003", filename=("shapes.txt",), fields=("shape_pt_lon",), label="shapes.txt::shape_pt_lon"),
    _ctx("number_out_of_range", "STP_003", filename=("stops.txt",), fields=("stop_lat",), label="stops.txt::stop_lat"),
    _ctx("number_out_of_range", "STP_005", filename=("stops.txt",), fields=("stop_lon",), label="stops.txt::stop_lon"),
    _ctx("number_out_of_range", "RCT_004", filename=("rider_categories.txt",), fields=("min_age", "max_age"), label="rider_categories.txt::min_age/max_age"),
    _ctx("number_out_of_range", "FRQ_008", filename=("frequencies.txt",), fields=("headway_secs",), value_range=(0, 0), label="frequencies.txt::headway_secs zero"),
    # Generic notices are resolved by filename/field. A partial sample stays
    # CONTEXT, so an unseen field cannot be presented as exact parity.
    # invalid_time / invalid_float — resolved by field context (#155). A flat mapping would be
    # wrong: MD emits one code for two separate fields, and we have two separate owning rules.
    _ctx("invalid_time", "STM_003", filename=("stop_times.txt",), fields=("arrival_time",), label="stop_times.txt::arrival_time"),
    _ctx("invalid_time", "STM_004", filename=("stop_times.txt",), fields=("departure_time",), label="stop_times.txt::departure_time"),
    _ctx("invalid_float", "FAR_002", filename=("fare_attributes.txt",), fields=("price",), label="fare_attributes.txt::price"),
    _ctx("invalid_integer", "TRP_005", filename=("trips.txt",), fields=("direction_id",), label="trips.txt::direction_id"),
    # missing_required_file
    #
    # MobilityData reports one code for every file it considers required, including the
    # conditionally required ones. `ARC_004` only covers the five unconditionally required
    # files, so a flat `missing_required_file -> ARC_004` row makes the conditional case
    # look like blindness. The full-catalog audit hit exactly that on `mdb-2933`: MD named
    # `feed_info.txt`, and `ARC_031` had already fired (#145).
    _ctx("missing_required_file", "ARC_031", filename=("feed_info.txt",), label="feed_info.txt::required when translations.txt is present"),
    _ctx(
        "missing_required_file", "ARC_004",
        filename=("agency.txt", "stops.txt", "routes.txt", "trips.txt", "stop_times.txt"),
        label="the five unconditionally required files",
    ),
    # invalid_url — same generic shape. The map covered three of the six URL fields
    # MobilityData actually reports, so stop_url alone accounted for 10 feeds of apparent
    # blindness. Each pair below was verified against the run (#146).
    _ctx("invalid_url", "AGN_003", filename=("agency.txt",), fields=("agency_url",), label="agency.txt::agency_url"),
    _ctx("invalid_url", "AGN_008", filename=("agency.txt",), fields=("agency_fare_url",), label="agency.txt::agency_fare_url"),
    _ctx("invalid_url", "RTS_005", filename=("routes.txt",), fields=("route_url",), label="routes.txt::route_url"),
    _ctx("invalid_url", "STP_042", filename=("stops.txt",), fields=("stop_url",), label="stops.txt::stop_url"),
    _ctx("invalid_url", "BKR_021", filename=("booking_rules.txt",), fields=("info_url",), label="booking_rules.txt::info_url"),
    _ctx("invalid_url", "BKR_020", filename=("booking_rules.txt",), fields=("booking_url",), label="booking_rules.txt::booking_url"),
    _ctx("invalid_url", "FIN_009", filename=("feed_info.txt",), fields=("feed_contact_url",), label="feed_info.txt::feed_contact_url"),
    _ctx("invalid_url", "FIN_002", filename=("feed_info.txt",), fields=("feed_publisher_url",), label="feed_info.txt::feed_publisher_url"),
    # run38: tdg-83304 and tdg-83429 (attributions.txt) both get ATR_007.
    _ctx("invalid_url", "ATR_007", filename=("attributions.txt",), fields=("attribution_url",), label="attributions.txt::attribution_url"),
    # missing_required_field
    #
    # Same shape as missing_required_file: MobilityData emits one code for every required
    # field in every file, so a two-rule map made 35 feeds look like blindness. Each pair
    # below was verified against the full-catalog run -- the named rule actually fires on
    # the feeds MobilityData reports for that field (#146).
    _ctx("missing_required_field", "AGN_002", filename=("agency.txt",), fields=("agency_name",), label="agency.txt::agency_name"),
    _ctx("missing_required_field", "AGN_003", filename=("agency.txt",), fields=("agency_url",), label="agency.txt::agency_url"),
    _ctx("missing_required_field", "AGN_004", filename=("agency.txt",), fields=("agency_timezone",), label="agency.txt::agency_timezone"),
    _ctx("missing_required_field", "RTS_004", filename=("routes.txt",), fields=("route_type",), label="routes.txt::route_type"),
    _ctx("missing_required_field", "TRP_035", filename=("trips.txt",), fields=("service_id",), label="trips.txt::service_id"),
    _ctx("missing_required_field", "TRP_031", filename=("trips.txt",), fields=("route_id",), label="trips.txt::route_id"),
    _ctx("missing_required_field", "STM_006", filename=("stop_times.txt",), fields=("stop_id",), label="stop_times.txt::stop_id"),
    _ctx("missing_required_field", "SHP_001", filename=("shapes.txt",), fields=("shape_id",), label="shapes.txt::shape_id"),
    _ctx("missing_required_field", "FIN_001", filename=("feed_info.txt",), fields=("feed_publisher_name",), label="feed_info.txt::feed_publisher_name"),
    _ctx("missing_required_field", "FIN_002", filename=("feed_info.txt",), fields=("feed_publisher_url",), label="feed_info.txt::feed_publisher_url"),
    _ctx("missing_required_field", "FIN_003", filename=("feed_info.txt",), fields=("feed_lang",), label="feed_info.txt::feed_lang"),
    _ctx("missing_required_field", "TRN_003", filename=("translations.txt",), fields=("language",), label="translations.txt::language"),
    _ctx("missing_required_field", "TRN_008", filename=("translations.txt",), fields=("translation",), label="translations.txt::translation"),
    _ctx("missing_required_field", "BKR_019", filename=("booking_rules.txt",), fields=("booking_rule_id",), label="booking_rules.txt::booking_rule_id"),
    _ctx("missing_required_field", "BKR_016", filename=("booking_rules.txt",), fields=("booking_type",), label="booking_rules.txt::booking_type"),
    # transfers.txt::min_transfer_time — PREEMPTIVE mapping. google/transit#640 made this field
    # Conditionally Required explicitly for `transfer_type=2`; when MobilityData applies the
    # provision, `missing_required_field` will arrive with this context. If the mapping is not
    # written now, it will fall directly into `md_mapped_missing` — the same false blindness
    # cleaned up in this session. It is silent today because v8.0.1 does not yet include #640.
    _ctx("missing_required_field", "TRF_005", filename=("transfers.txt",), fields=("min_transfer_time",), label="transfers.txt::min_transfer_time"),
    # Both are now mapped by #153 — the mapping became writable once the rule existed.
    # Order matters: the empty value has its own owning rule, not an FK/duplicate rule.
    _ctx("missing_required_field", "RTS_031", filename=("routes.txt",), fields=("route_id",), label="routes.txt::route_id"),
    _ctx("missing_required_field", "FLG_008", filename=("fare_leg_rules.txt",), fields=("fare_product_id",), label="fare_leg_rules.txt::fare_product_id"),
    # ⚠️ ONE PAIR IS DELIBERATELY UNMAPPED — the candidate rule does not fire on those feeds,
    # so writing a mapping would hide a gap (`classify_unmapped` philosophy, at field level):
    #   calendar.txt::sunday (1 feed) — MEASURED (#153): there was NO empty value. `CAL_025`
    #   ("calendar day field is empty") already exists and fires exactly once in tld-6756;
    #   `CAL_002` owns the invalid VALUE, `CAL_025` owns the missing value. No context mapping
    #   was written for CAL_025 because MD's only case in that context is already MATCH;
    #   writing it would not change the number, but would hide the decision.
    _ctx("invalid_date", "FIN_005", filename=("feed_info.txt",), fields=("feed_start_date",), label="feed_info.txt::feed_start_date"),
    _ctx("invalid_date", "FIN_006", filename=("feed_info.txt",), fields=("feed_end_date",), label="feed_info.txt::feed_end_date"),
    _ctx("invalid_date", "CAL_003", filename=("calendar.txt",), fields=("start_date",), label="calendar.txt::start_date"),
    _ctx("invalid_date", "CAL_004", filename=("calendar.txt",), fields=("end_date",), label="calendar.txt::end_date"),
    _ctx("invalid_date", "CLD_002", filename=("calendar_dates.txt",), fields=("date",), label="calendar_dates.txt::date"),
    _ctx("start_and_end_range_out_of_order", "CAL_005", filename=("calendar.txt",), label="calendar.txt::service range"),
    _ctx("start_and_end_range_out_of_order", "FIN_012", filename=("feed_info.txt",), label="feed_info.txt::feed range"),
    _ctx("start_and_end_range_out_of_order", "STM_007", filename=("stop_times.txt",), label="stop_times.txt::time range"),
    # missing_recommended_field
    _ctx("missing_recommended_field", "AGN_018", filename=("agency.txt",), fields=("agency_id",), label="agency.txt::agency_id (tek kuruluş)"),
    _ctx("missing_recommended_field", "RTS_025", filename=("routes.txt",), fields=("agency_id",), label="routes.txt::agency_id"),
    _ctx("missing_recommended_field", "FIN_013", filename=("fare_attributes.txt",), fields=("agency_id",), label="fare_attributes.txt::agency_id"),
    _ctx("missing_recommended_field", "FIN_007", filename=("feed_info.txt",), fields=("feed_version",), label="feed_info.txt::feed_version"),
    _ctx("missing_recommended_field", "FIN_014", filename=("feed_info.txt",), fields=("feed_start_date", "feed_end_date"), label="feed_info.txt::feed validity dates"),
    # MobilityData 9.0.1, run38 (2026-12-06): these fields were MD-ONLY only because no context existed.
    # DQ_020 fired on 1,213 of the 1,216 MD feeds (the other 3 carry ARC_035, trips.txt holds no usable trip);
    # PTH_025/008/029 fired on every MD feed (17/10/6).
    # 2026-12-09: DQ_020 leaves out on-demand (Flex) trips (MD issue #2319, open); MD 9.0.1 still counts
    # them, so MD-only on Flex feeds (local measurement: 66 of 87 Flex feeds lose the notice) is expected.
    _ctx("missing_recommended_field", "DQ_020", filename=("trips.txt",), fields=("trip_headsign",), label="trips.txt::trip_headsign"),
    _ctx("missing_recommended_field", "PTH_025", filename=("pathways.txt",), fields=("length",), label="pathways.txt::length"),
    _ctx("missing_recommended_field", "PTH_008", filename=("pathways.txt",), fields=("stair_count",), label="pathways.txt::stair_count"),
    _ctx("missing_recommended_field", "PTH_029", filename=("pathways.txt",), fields=("traversal_time",), label="pathways.txt::traversal_time"),
    # run38: TRP_019 equals MobilityData's count exactly on all 8 feeds with trips.txt::shape_id.
    _ctx("missing_required_field", "TRP_019", filename=("trips.txt",), fields=("shape_id",), label="trips.txt::shape_id (continuous service)"),
    _ctx("missing_required_field", "SHP_001", filename=("shapes.txt",), fields=("shape_id",), label="shapes.txt::shape_id"),
)


CONTEXT_BY_CODE: dict[str, tuple[ContextMapping, ...]] = {}
for _mapping in CONTEXT_MAPPINGS:
    CONTEXT_BY_CODE.setdefault(_mapping.md_code, []).append(_mapping)
CONTEXT_BY_CODE = {code: tuple(entries) for code, entries in CONTEXT_BY_CODE.items()}


    # These decisions are deliberately separate from the mapping. A code can be
# known and reviewed as a real coverage gap without being assigned an Analyzer
# rule (and therefore without being silently dropped from parity_md_only.csv).
UNMAPPED_DECISIONS = {
    "stop_has_too_many_matches_for_shape": (
        "structural-fault-owns-it",
        "Re-adjudicated 2026-11-13; the earlier 'disjoint' reason was wrong. MobilityData's geometric "
        "matching runs on every trip, with or without shape_dist_traveled, and raises this code when a "
        "shape has more than 20 local distance minima within 100 m of a stop. That is a symptom, and on "
        "the feeds read the cause is already reported. mdb-1947, mdb-1933 and mdb-3412: two routes "
        "share one shape_id with repeated shape_pt_sequence values, so the sorted points zigzag "
        "between them (SHP_008 duplicate key). tdg-83746: shape '110' repeats a 22 km route 36 times "
        "for a 60-minute trip (SHP_014 end far from last stop, SHP_012, SHP_026 36,000 points). "
        "mdb-2596: trip '2sun2' runs 10 hours and visits the stop 15 times (OPR_007 repeated pattern, "
        "STM_043 360 stops). mdb-1900: the shape enters 100 m of the stop 1-3 times; MobilityData "
        "counts 23-24 because small zigzags inside that radius each make a new minimum, so the count "
        "measures shape noise rather than a defect. No separate rule is written.",
    ),
    # 🔴 2026-08-19: these two codes were RECORDED as "genuine-gap", and the DECISION WAS WRONG.
    # The ledger said "would need its own rule"; the rules already existed and fired.
    # The search location was wrong: consistency checks are not all under the TRF_ prefix; one is
    # in the XFL_ group. The finding that TRF_006/003 are EXISTENCE checks was correct; what was
    # missing was the question "does another rule already do this?" Build the candidate list by
    # WHAT THE RULES MEASURE, not by rule name.
    "feed_expiration_date30_days": (
        "config-dependent",
        "The MD notice is a feed_info-level 30-day horizon. FIN_019 uses a 7-day default, but "
        "feed_info_expiry_warning_days=30 makes it semantically equivalent for the same horizon; "
        "do not claim exact parity unless the audit run uses that 30-day configuration. CAL_008 "
        "remains a separate per-calendar-service horizon.",
    ),
    "feed_valid_beyond_total_service_window": (
        "deprecated-md-only",
        "MobilityData marks this notice deprecated. Its containment direction is not an exact "
        "counterpart of CAL_014, which checks service windows against feed dates.",
    ),
    "start_and_end_range_equal": (
        "deprecated-md-only",
        "MobilityData marks this generic range notice deprecated; the Analyzer intentionally "
        "does not alias the equal-range frequencies variant to FRQ_005.",
    ),
    "unused_trip": (
        "exact-parity",
        "MobilityData's unused_trip means a trip has no stop_times row; XFL_002 is the "
        "Analyzer rule for the same zero-stop trip condition.",
    ),
    "missing_recommended_field": (
        "context-dependent",
        "This is a generic MD code. The known routes/fare/feed-version/feed-validity contexts "
        "are mapped above; agency.txt agency_id is optional for a single standard GTFS agency "
        "and therefore has no safe one-rule alias.",
    ),
}


    # ── INTENTIONAL DIVERGENCES: adjudicated, not re-litigated ────────────
    # Divergence for these MD codes is EXPECTED behavior; status becomes "EXPLAINED" and does
    # not enter parity_unexplained.csv. The goal is to avoid manually filtering the same 90+
    # rows on every run → output should contain only UNEXPLAINED deltas.
#
    # ⚠️ RULE: adding a record here does NOT mean "ignore it", but "it was adjudicated and
    # the reason is this". DO NOT ADD UNJUSTIFIED RECORDS — an unjustified list becomes a blind
    # spot that nobody can question later. A new code must first appear in MD-ONLY / MISS, be
    # adjudicated, and ONLY THEN land here.
    # Source: 2×20-feed campaign (memory: project_20feed_campaign) + MD_PARITY_GUIDE.
BY_DESIGN = {
    "transfer_with_suspicious_mid_trip_in_seat":
        "Kullanıcı kararı 2026-12-02: eklenmedi. Korpusta yalnız mdb-3716 National Rail (GB), 3.387 uyarı; "
        "4.529 koltukta aktarma satırının ölçümü: 1.726 birleşme, 1.647 bölünme (sefer ortası meşru), 153 "
        "Caledonian Sleeper gece beklemesi; gerçek hata 0. MD kendi açıklamasında 'bilerek modelliyorsanız "
        "yok sayın' der.",
    "missing_trip_edge":
        "OTORİTE AYRIMI, gerekçesi k6_analytics.rs'te yazılı ve ölçüldü. Spec `arrival_time` "
        "için 'Required for the first and last stop in a trip' der — NORMATİF. `departure_time` "
        "için böyle bir madde YOKTUR (yalnız timepoint=1'de zorunlu); MD yine de ikisini birden "
        "arar ve gerekçesini spec'in 'enter the same value' ÖNERİSİNE dayandırır. Bizde "
        "STM_015/016 yalnız `arrival_time`'ı Spec·Kritik olarak ölçer; departure tarafını "
        "STM_034 (Interop, K2) zaten kapsar. Tek kuralda birleştirmek, normatif olmayan bir "
        "vakayı R1 yayın kapısına sokardı. Sonuç: MD alan başına 2, biz satır başına 1 → "
        "14. korpus koşumunda DOKUZ feed'de tam 2.0x (tdg-81645/81648/81649/81650/81651/81652, "
        "tdg-83921, ntd-40056, mdb-2165, mdb-370). Katsayının tam 2.0 olması bunun granülerlik "
        "olduğunun kendi kanıtıdır.",
    "unknown_file":
        "BİZ-DOĞRU (GTFS-JP farkındalığı): MD `agency_jp.txt`/`office_jp.txt` dosyalarını "
        "tanımıyor ve 'bilinmeyen dosya' işaretliyor; biz GTFS-JP profilini destekliyoruz "
        "→ 0'ımız DOĞRU. 250-feed: tek vaka mdb-3175 (Tokyo Toei, MD=2). MD ile eşitlemek "
        "gerçek JP feed'inde regresyon olurdu (backlog: jp_ kararı).",
    "route_long_name_contains_short_name":
        "İKİ BİLİNÇLİ KOL, ikisi de kayıtlı. (1) EŞİK: `RTS_022` eşit-olmayan içerme için kısa adın "
        "EN AZ 2 KARAKTER olmasını ister — `short='5', long='Route 5A'` yanlış pozitifini önlemek için "
        "(karar RTS_022 kartında yazılı). Tam katalog koşumunda bu koda düşen 13 feed'in 24 örneğinin "
        "22'si TEK KARAKTERLİ kısa addır. (2) YAPISAL: kalan 2 örnek `mdb-2711`'de tam eşitliktir "
        "(`short=long='LINEA 1'`) ve normalde ateşlerdi; o feed'de `trips.txt`/`stop_times.txt` YOK, "
        "sonuç PARTIAL ve ARC_004 — K6 hat-adı analitiği hiç koşmuyor. Yapısal hata sahiplenir (#146).",
    "equal_shape_distance_diff_coordinates_distance_below_threshold":
        "ATIF SINIRI, körlük değil. Üç kardeş kural aynı olguyu hassasiyete göre böler: `SHP_023` "
        "koordinatlar AYNI · `SHP_029` eşik-altı farklı (BİLGİ, weight 0) · `SHP_028` eşik-üstü (hata). "
        "MD ise tek eşik-altı kodu basar. Koşumda bu koda düşen 11 feed'in 11'i de `SHP_023` alıyor — "
        "yani noktalar bizim okumamızda ÖZDEŞ, MD'nin hesabında alt-metre farklı. Vaka görülüyor ve "
        "raporlanıyor, yalnız kardeş kurala atfediliyor. SHP_029 kartı MD paritesinin TESPİT düzeyinde "
        "olduğunu zaten söylüyor (#146).",
    "single_shape_point":
        "BİZ-DOĞRU (atıf kararı, çift sayımı önler): `SHP_006` yalnız KULLANILAN shape'lere bakar. "
        "Kullanılmayan tek-noktalı kayıt zaten `SHP_018` (öksüz shape) kapsamındadır ve aynı kök "
        "nedeni iki notice'a bölmek puanı şişirirdi — gerekçe `k5_derived.rs`'te yazılı. "
        "Tam katalog koşumunda bu koda düşen 11 feed'in 11'i de SHP_018 alıyor, hiçbiri SHP_006 "
        "almıyor: yani vaka görülüyor, başka kurala atfediliyor. MD referans durumuna bakmaz (#146).",
    "unknown_column":
        "BİZ-DOĞRU (GTFS-JP farkındalığı) — `unknown_file` kararının SÜTUN İKİZİ, aynı gerekçe. "
        "MD `jp_` önekli sütunları tanımıyor ve 'bilinmeyen sütun' işaretliyor; `ARC_017` bu "
        "öneki BİLEREK atlar (`k1_parse.rs`, 'jp_ prefix = GTFS-JP uzantısı, atla'). Tam katalog "
        "koşumunda bu koda düşen 327 feed'in 327'si SALT `jp_` sütunudur — istisna YOK "
        "(`jp_trip_desc` 332 · `jp_pattern_id` 294 · `jp_parent_route_id` 41 · `jp_office_id` 7). "
        "MD ile eşitlemek her GTFS-JP feed'ini gürültüye boğardı → 0'ımız DOĞRU. "
        "⚠️ Bu karar YALNIZ sıfır-saydığımız hâli kapsar: `comment`, `trans_id`, `shape_dist_traveleded` "
        "gibi gerçek bilinmeyen sütunlar zaten ARC_017 üretiyor ve md_mapped_under/over'da görünür; "
        "onlar granülerlik sorusudur, kapsam değil (#146).",
    "non_ascii_or_non_printable_char":
        "TOPLULAMA. MD bu kodda iki olguyu birleştirir: yazdırılamayan karakter (bizde ARC_021) ve "
        "ID alanında ASCII dışı karakter (bizde ARC_037, 2026-10-13). Spec ID için 'Using only "
        "printable ASCII characters is recommended' der; eski 'MD over-fire' hükmü YANLIŞTI "
        "(run 38363983999: 833 feed, 242'si JP dışı — 'niedziele i święta', 'Kesälinja La-Su'). "
        "MD değer başına sayar (bir feed'de 58K), ARC_037 dosya başına tek özet ve skor dışıdır.",
    "platform_without_parent_station":
        "TOPLULAMA. MD yalnız platform_code DOLU + parent_station BOŞ durağı işaretler (eski 'MD her "
        "parent'sız durağı işaretler' gerekçesi YANLIŞTI — jbda-akishimacity: 114 parent'sızdan 2'si). "
        "Spec platform_code'u 'a platform stop (a stop belonging to a station)' diye tanımlar. 2026-10-13'ten "
        "beri STP_045 (Bilgi, skor dışı) feed başına tek özetle ölçer; MD durak başına sayar. STP_032 "
        "yalnız pathway uç noktası olan peronlara bakar.",
    "mixed_case_recommended_field":
        "DQ_018 yalnız ALL-CAPS işaretler; spec yalnız 'Mixed Case (not ALL CAPS)' der. MD harfi "
        "büyük/küçük olmayan yazılarda (JP 567/985 feed, ör. '吉野・焼笹線') ve kod niteliğindeki "
        "değerlerde ('0GAJ', 'F-SJR-MOY', 'trip_bajada_10.0') ya da küçük harfli marka adlarında "
        "('rab', 'walz', 'enno') da uyarır (run 38363983999, JP dışı örnekler okundu).",
    "missing_recommended_field":
        "Bizde tek MD koduna karşılık BİRDEN ÇOK kural var (DQ_003/004, RTS_025, FIN_013/018) "
        "→ üst-küme; eşleşme 1-1 değil, sayı kıyası anlamsız.",
    "foreign_key_violation":
        "STM_002 distinct-stop agregasyonu (biz 4, MD 2886 per-row) — #2. corpus'ta doğrulandı.",
    "duplicate_key":
        "Dosya bağlamı `_ctx` ile eşlenir (shapes→SHP_008, fare_rules/calendar_dates→DQ_021, "
        "transfers→TRF_012/016, frequencies→FRQ_011; 2026-10-13). Kalan sayı farkı toplulamadır: "
        "SHP_008 shape başına, DQ_021 servis/dosya başına özetler, MD satır başına sayar "
        "(mdb-2668 calendar_dates: MD 16.228 satır / DQ_021 62 servis, hepsi örnek listede).",
    "trip_distance_exceeds_shape_distance_below_threshold":
        "SHP_025 eşik altı varyantı — bizim eşiğimiz farklı, kapsam kararı.",
    "stops_match_shape_out_of_order":
        "SHP_017 bilinçli tutucu: 500 m projeksiyon toleransı + 3 durakta toparlanma filtresi, "
        "Bilgi/Analytics. Tamamen ters shape SHP_016'ya gider (run 38363983999: MD-yalnız 250 "
        "feed'in 43'ünde SHP_016 var). mdb-10 örneği: iki eşleşme ~400 m, tolerans içinde. "
        "Monoton projeksiyon workplan'da açık.",
    "unused_trip":
        "XFL_002 ile exact-parite: trips.txt'te tanımlı ancak stop_times.txt'te hiç satırı olmayan trip.",
    # ── Already adjudicated in MAP comments, made machine-readable ──
    # ── UNDECIDABLE (sprint ilkesi: "undecidable = bulgu") ──
    "stop_too_far_from_shape_using_user_distance":
        "SHP_024'e eşlenir. tdg-83134'teki boşluklu koordinat vakası trim edilmiş payload ile "
        "kapandı (SHP_024=69; MD=124). Run 38363983999'da MD-yalnız kalan 3 feed (mdb-3107 "
        "Verviers-Central 106 m, mdb-3108 Biləcəri 114 m, tld-715 Coina 136 m) raylı hat: "
        "stop_far_from_shape_m_rail = 200 m bilinçli eşik, MD 100 m genel eşik.",
    "service_has_no_active_day_of_the_week":
        "Exact CAL_006 parity. #123 fixed the false negative caused by whitespace-wrapped "
        "weekday zeros: K2 trims only the numeric payload for the weekly-pattern decision, "
        "keeps DQ_016 as the lexical root, and retains CAL_002 for trim-after invalid values. "
        "Same-input mdb-2830 replay recovered 12 CAL_006 findings (services 3308, 3317, "
        "3318, 3338, 3350, 3352, 3354, 3356, 3360, 3362, 3366, 3367); calendar_dates "
        "additions remain an informational dates-only case.",
    "future_feed":
        "future_calendar ile AYNI eksen: MD FEED seviyesinde tek notice, CAL_017 servis başına. "
        "Sayı kıyası anlamsız.",
    "future_calendar":
        "GRANÜLERLİK TERSİ: MD FEED seviyesinde TEK notice basar (örnek: {minServiceStartDate, "
        "currentDate}), CAL_017 ise SERVİS başına. mdb-777: biz 67 (67 servis) ↔ MD 1. "
        "Sayı kıyası anlamsız; içerik aynı.",
    "route_color_contrast":
        "Ölçüt farkı: RTS_008 WCAG oranı < 3:1, MD rec601 luma farkı < 72. Çoğu feed'de biz "
        "fazlayız; MD-yalnız 12 feed'in 9'u WCAG 3,06-3,89 (siyah üzerine kırmızı/mor) — bizim "
        "eşiğin üstünde. Kalan 3'ü (mdb-1065/2653/465, sarı/beyaz ≈1,5) renk değeri boşlukla "
        "dolu olduğu için hesaplanmıyordu; 2026-10-13'ten beri kırpılmış renkle ölçülüyor (RTS_006/007 ham hükmü korur).",
    "trip_distance_exceeds_shape_distance":
        "SHP_025 eşiği >%0,1 (yuvarlamayı tolere eder, SHP_029 felsefesi). mdb-1909: 170 "
        "aşımın 165'i <%0,1 = yuvarlama → biz 5 doğru, MD 170'in hepsini basar.",
    "trip_distance_exceeds_shape_distance_below_threshold":
        "Aynı SHP_025 eşik kararının eşik-altı varyantı — bkz. yukarısı.",
    "service_extends_far_in_the_future":
        "EŞİK FARKI, yapılandırılabilir: max_calendar_future_years=3 (yıl-granüler, tutucu); "
        "MD ~1-2 yıl daha agresif → 2028'i işaretler, biz etmeyiz.",
    "fast_travel_between_consecutive_stops":
        "OVER bilinçli, İKİ bileşen (mdb-767 ile ölçüldü): (1) EŞİK — bizimkiler daha SIKI: "
        "otobüs 120 (MD 150), rail 300 (MD 500); tram/metro/feribot/teleferik AYNI. Yapılandırılabilir "
        "(max_speed_*_kmh). mdb-767: 87 bulgunun 55'i tam bu bantta. (2) MESAFE — biz shape "
        "projeksiyonu (yolun GERÇEK uzunluğu) kullanırız, MD kuş uçuşu (haversine) → hızımız "
        "sistematik olarak yüksek. AYNI segmentte ölçüldü (U2847Z301→U2848Z301, Srbsko→Beroun): "
        "biz 642,2 km/h vs MD 539,1 km/h = 1,19× (MD distanceKm 4,49 → bizimki ~5,35). "
        "Araç yolu takip ettiği için bizim mesafemiz DAHA DOĞRU; birleşik etki ~1,5×. "
        "Shape projeksiyonu Haversine'den kısa olamaz; alt-sınır clamp'i self-near/crossing "
        "shape kaynaklı STM_014 false-negative'lerini önler. #121 ayrıca K2 strict whitespace "
        "kökü nedeniyle kaybolan sayısal stop koordinatlarını K6'da recover eder: aynı-input "
        "replay mdb-510'da STM_014=4, mdb-2712'de STM_014=139 üretti (MD sırasıyla 32 ve 51; "
        "farklar threshold/mesafe ve analyzer segment agregasyonu açısından hâlâ adjudication "
        "gerektiriyor). mdb-2712 pinned 801515, 1049→253 segmenti artık trace edilebilir.",
    "trip_headsign_matches_intermediate_stop":
        "Run 38363983999 (MD-yalnız 286 feed): MD halka hatta ilk=son durak adını (jbda-chikumacity "
        "'屋代駅') ve aynı adlı iki terminal durağının sondan ikincisini (mdb-1024) 'ara durak' "
        "sayıyor; TRP_020 terminal adını atlıyor, doğru. Kalan OVER = YAKIN-YAZIM farkı, bilinçli bırakıldı. 2026-07-17 fix'i (107f929) asıl "
        "FP'yi kapattı (terminal ADI headsign ise atla → mdb-1294: 9.162→171). Kalanlar: "
        "headsign 'MONTI SAN PAOLO/CONFORTI' ↔ terminal 'MONTI S. PAOLO/CONFORTI' = aynı yer, "
        "kısaltma. Çözüm bulanık eşleştirme olurdu → gerçek vakaları bastırma riski; bir FP "
        "sınıfını başkasıyla takas etmeye değmez. TRP_020 INFO/Analytics, SKORU ETKİLEMEZ → "
        "gürültü, zarar değil.",
    "trip_coverage_not_active_for_next7_days":
        "FARKLI EKSEN, ikisi de savunulabilir. MD: 'ÖNEMLİ SAYIDA seferin koştuğu tarih "
        "aralığı' (majority-window) hesaplar ve [bugün, bugün+7] o pencerenin İÇİNDE "
        "olmalıdır (rules.html). TRP_023: 'önümüzdeki 7 günde HERHANGİ bir aktif servis "
        "var mı' — kendi adına birebir sadık. Kanıt mdb-1131 (Vaasa, 2 mevsim): yaz "
        "servisi 566 sefer 1 Haz-2 Ağu AKTİF (17 Tem'de 278 sefer koşuyor) → bizim 0'ımız "
        "DOĞRU; MD kışı (733 sefer, 3 Ağu-31 Ara) 'significant' seçip pencere başlamadı "
        "diye uyarıyor. Aynı desen mdb-2021/2240'te: pencere 1-2 gün SONRA başlıyor, MD "
        "yine uyarıyor (tam kapsama istiyor). NOT: MD'nin ekseni ('kapsama inceliyor') "
        "bizde YOK — yeni kural adayı olabilir, ayrı ürün kararı.",
    "missing_bike_allowance":
        "İKİ YÖNLÜ fark, ikisi de bilinçli: (1) KAPSAM — MD YALNIZ FERİBOT seferlerine bakar "
        "(rules.html: 'All ferry trips should have a valid value in bikes_allowed'), TRP_021 TÜM "
        "seferlere bakar → biz daha geniş, MD'nin vakalarını kapsıyoruz. (2) GRANÜLERLİK — TRP_021 "
        "feed-özeti (tek notice + 5 örnek), MD per-trip (mdb-2933: 118). Sayı kıyası anlamsız; "
        "AGG_RULES'a da eklendi. NOT: MD 'geçerli değer yok' der → GEÇERSİZ değeri de sayar "
        "(ör. bikes_allowed=5); bizde o TRP_007'ye (enum ihlali) gider, TRP_021'e değil. "
        "2026-10-13: TRP_021 artık 0'ı da 'bilgi yok' sayıyor (spec: '0 or empty - No bike "
        "information'); run 38363983999'daki 43 MD-yalnız feed'in nedeni buydu (mdb-1257 hep 0).",
    "unexpected_enum_value":
        "Kalan fark YALNIZ route_type: MD temel 0-12 dışını 'beklenmedik' sayar, oysa "
        "genişletilmiş tipler (700 otobüs, 702 ekspres, 200 otokar, 109 banliyö, 712 okul, "
        "715 talep-esaslı) GEÇERLİ ve biz kabul ediyoruz → 0'ımız DOĞRU, MD over-fire. "
        "250-feed: 4.434 örneğin 4.434'ü route_type. Alan-bazlı vakalar MATCH kalır "
        "(EXPLAINED yalnız non-MATCH'i ezer): direction_id→TRP_005 26=26, transfers→FAR_005 6=6. "
        "stop_times timepoint→STM_022 ve drop_off_type→STM_010 bağlamı 2026-10-13'te eklendi "
        "(mdb-2805: MD 3.000 = STM_022 '3000 rows' özeti).",
}


def classify_unmapped(code: str) -> tuple[str, str]:
    return UNMAPPED_DECISIONS.get(code, ("unreviewed", "No adjudication recorded for this MD code."))


# A code can be correctly mapped and still diverge at scale, because the two validators
# made different product decisions about the same input. Recording those here keeps the
# count honest: a divergence with a decision behind it is not an open finding, and a
# prose-only note would be dropped from any tally that reads this module.
#
# Key is the MD code; value is (decision, reasoning).
MAPPED_DIVERGENCE_DECISIONS = {
    # ── Run26 review decisions, keyed by MD code (run38 showed them as unexplained OVER) ──
    # The rule-keyed ledger (fp_adjudication.tsv) already held these; the parity audit reads only this table.
    "big_gap_in_service": (
        "md-implementation-limit",
        "MobilityData's ServiceSpreadValidator reads only calendar.txt services, so services defined only in "
        "calendar_dates.txt are never checked; CAL_007 checks both. Run26: jbda-chiryucity (a monthly service). "
        "run38: 15 feeds where we report three times or more.",
    ),
    "expired_calendar": (
        "md-implementation-limit",
        "ExpiredCalendarValidator has the same calendar.txt-only limit; CAL_013 also sees calendar_dates.txt "
        "services. Run26: mdb-1032, MobilityData sees 3 of 11 ended services. run38: 7 feeds.",
    ),
    "leading_or_trailing_whitespaces": (
        "md-implementation-limit",
        "MobilityData treats a cell holding only whitespace as empty and skips it; DQ_016 reports it. Its "
        "documentation states this limit. run38: 7 feeds where we report three times or more.",
    ),
    "equal_shape_distance_same_coordinates": (
        "tolerance-by-design",
        "MobilityData compares shape_dist_traveled for exact equality, so two values differing in the 13th "
        "digit count as different (mdb-2689: 5326.61263991709529 vs ...788564); SHP_023 uses a tolerance. "
        "run38: 3 feeds.",
    ),
    "equal_shape_distance_diff_coordinates": (
        "tolerance-by-design",
        "Same exact-equality versus tolerance difference as equal_shape_distance_same_coordinates; SHP_028 "
        "is the above-threshold side. run38: 1 feed.",
    ),
    # ── MobilityData 9.0.1, run38 (47693901364), 2026-12-06 ─────────────────────
    "csv_parsing_failed": (
        "md-implementation-limit",
        "MobilityData's CSV reader stops at the first RFC 4180 quote error and reports this code; the file is "
        "not validated further. In run38 all 13 MD feeds carry 'Unescaped quote character' or 'Unexpected "
        "character following quoted value' in the message, and all 13 also get ARC_033 on the same defect. A "
        "second, older cause is the reader's 4,096-character field limit (mdb-982, 'Length of parsed input "
        "(4097) exceeds'): no quote error there, so ARC_033 stays 0 and the pair is explained, not a gap.",
    ),
    # ── Corpus run 17, 2026-09-12 ────────────────────────────────────────────
    # ⚠️ This table is keyed by MD CODE; `fp_adjudication.tsv` is keyed by RULE IDENTITY.
    # Decisions for `md_mapped_under`/`over` rows come from HERE through `classify_divergence`
    # — adding those buckets to the rule ledger will not close them.
    "invalid_row_length": (
        "md-implementation-limit",
        "mdb-3215 in md_mapped_missing with a single MobilityData notice against zero of ours, and "
        "its run on that feed is partial_internal: the validator crashed part way with a "
        "NullPointerException in BlockTripsWithOverlappingStopTimesValidator followed by an "
        "OutOfMemoryError, so it reported 99,401 notices out of a feed where we complete with "
        "2,323,976. A count taken from a crashed run carries no information. Its single sample is "
        "also demonstrably wrong: it names stops.txt row 87479 as carrying 10 fields against a "
        "header of 11, and that row was read back from the archive the run used, verified by the "
        "member CRC 0xf619a530 in the central directory. The row holds 10 commas, so 11 fields, "
        "and an RFC 4180 parse of the whole file returns 552,956 data rows with no length mismatch "
        "anywhere. Line endings are CRLF throughout with no bare CR or LF, and the physical line "
        "count equals the record count, so no row is split by an embedded newline. The twin feed "
        "mdb-784 carries the same sha256 and MobilityData reports no invalid_row_length on it at "
        "all, which makes this notice an artifact of the crashed run rather than a property of the "
        "feed. Our zero is correct, and ARC_012 is not blind on that file: it fires on stops.txt in "
        "five other feeds of the same run. The same feed and its twin mdb-784 are the standing "
        "evidence for MobilityData's stop_times crash class.",
    ),
    "invalid_integer": (
        "scope-difference",
        "Four feeds, and in every one the audit compares MobilityData's whole code total against "
        "our count for a single context. invalid_integer is generic across files and fields while "
        "the mapping resolves one context from its two sample notices. mdb-2727 settles it "
        "arithmetically: MobilityData reports 103,211, we report 1,590 under RTS_004 for "
        "routes.txt route_type plus 101,621 under CLD_003 for calendar_dates exception_type, which "
        "is exactly 103,211. Every finding is reported on our side. The exception_type context is "
        "already registered in the mapping; the script never reaches it because MobilityData's "
        "samples do not show it. mdb-1830, mdb-2838 and ntd-332 are the same shape.",
    ),
    "empty_column_name": (
        "scope-difference",
        "mdb-3226 and mdb-1880 in md_mapped_over, 6 against 25 and 1 against 3. The mapping is "
        "wider than the code: ARC_017 reports every column the GTFS spec does not define, while "
        "MobilityData's code covers only a column whose name is empty. Every empty name is an "
        "unknown column but not the reverse, so our count is larger by construction. ARC_017 is "
        "Info and Quality, so nothing reaches a score.",
    ),
    "route_short_name_too_long": (
        "scope-difference",
        "tdg-81996, 61 against 62, a single route apart. RTS_010 is entity scoped on route_id and "
        "so is MobilityData's code; a one-route edge on a length threshold is not worth a feed "
        "download. Low severity and Quality class.",
    ),
    "missing_prior_notice_duration_min": (
        "scope-difference",
        "mdb-3234, 11 against 12, a single booking rule apart. Same reasoning as "
        "route_short_name_too_long: both sides are entity scoped and the gap is one record.",
    ),
    "stop_without_location": (
        "scope-difference",
        "Eight feeds in md_mapped_over at a ratio of exactly 2.0 in every one of them, 349 MD notices "
        "against 698 of ours. One MD code maps to two of our rules, STP_006 for the missing latitude and "
        "STP_007 for the missing longitude, so a stop lacking both coordinates yields two findings here and "
        "one there. Arithmetic of the mapping, not a scope difference, and the exact factor of two across "
        "all eight feeds is the proof.",
    ),
    "transfer_with_invalid_trip_and_stop": (
        "scope-difference",
        "mdb-1078 and mdb-2425 in md_mapped_under at a ratio of exactly 2.0, the mirror of "
        "stop_without_location. MD counts each end of the transfer separately where XFL_021 raises one "
        "finding for the row.",
    ),
    "number_out_of_range": (
        "scope-difference",
        "tfs-70 in md_mapped_over at a ratio of 713, 11 MD notices against 7,850 of ours, which is a "
        "mapping mismatch rather than a coverage gap. MD splits the two failure modes into separate codes: "
        "invalid_float for a value it cannot parse, raised 88,657 times on this feed, and "
        "number_out_of_range for a value that parses but falls outside the range, which is the 11. STP_003 "
        "and STP_005 merge both. The feed writes coordinates with comma decimals, so almost everything "
        "lands in the unparseable bucket that this code does not point at.",
    ),
    "stop_without_stop_time": (
        "scope-difference",
        "Appears in both directions, under on 10 feeds and over on 2, which already argues against a "
        "systematic gap. Where the counts are large the differences are under one percent: 1,466 against "
        "1,454 on mdb-1074 and mdb-1306, 3,329 against 3,310 on mdb-1307, 3,579 against 3,506 on mdb-1305. "
        "Whether a stop counts as unused depends on how each tool treats stops reached only through a "
        "parent station or a location group, and that definitional edge is the whole of it. STP_020 is "
        "Analytics class, so no score and no gate.",
    ),
    # #162: `md_mapped_missing` — MD reports it, while the mapped rule is silent.
    "missing_required_field": (
        "structural-fault-owns-it",
        "Four feeds, and all four carry a wholly empty CSV row: routes.txt on tld-7825/7876/7877 and "
        "feed_info.txt on tld-4327 are literally ',,,,,'. ARC_018 reports that row and it never reaches K2, "
        "so RTS_031, RTS_004, FIN_001 and FIN_002 cannot fire on it. Deliberate and documented on the "
        "RTS_031 card: a wholly empty row is one fault, not thirteen missing fields. ARC_018 fires on both "
        "inspected feeds, verified against the run's analyzer-rules.csv.",
    ),
    "invalid_color": (
        "structural-fault-owns-it",
        "tfs-342, 2 findings against RTS_006/RTS_007. Downloaded in run 38363983999 (sha256 dd6e31b9..., "
        "the earlier 403 is gone): routes.txt rows 22 and 57 carry route_color as a single space (\" \"). "
        "MobilityData trims to '' and still reports invalid_color. Trimmed, the optional field is empty and "
        "there is no colour to judge; the fault is the whitespace, which DQ_016 reports on routes.txt "
        "(45 rows, route_color among the affected columns, raw sample route_color=\" \").",
    ),
    "pathway_unreachable_location": (
        "scope-difference",
        "mdb-767 and mdb-990. MobilityData checks reachability for platforms, boarding areas and generic "
        "nodes alike; mdb-767 carries 250 boarding areas and 629 generic nodes among its 19,040 stops. "
        "PTH_012 is written around the locked-platform provision and asks a narrower question. The two rules "
        "answer different questions on the same file rather than one of them being wrong, which is why the "
        "mapping between them was never exact. Widening PTH_012 or adding a sibling rule is a design "
        "decision, not a bug fix.",
    ),
    "block_trips_with_overlapping_stop_times": (
        "config-dependent",
        "tld-7929, 3 findings. TRP_022 does compare trips with different service_ids inside a block - #29 "
        "added a calendar-intersection cache precisely so that variant services in one block are only "
        "compared when they actually run on a common day, after an earlier version produced 201,476 findings "
        "against MobilityData's 908 on TriMet. MobilityData's samples here cite intersection date 20230103, "
        "three and a half years before the run date, on a feed whose calendar has expired. The overlap "
        "existed in 2023 and does not exist in any service day we evaluate. Inferred from the intersection "
        "date in their sample rather than from reading the cache against this feed.",
    ),
    "inconsistent_route_type_for_block_id": (
        "structural-fault-owns-it",
        "Run 38363983999 re-reads this after #169 closed on decision A (identities stay raw, #85). "
        "mdb-2653 (MD 902 / TRP_024 0): routes.txt pads route_id to a fixed width ('10T0001C1  ' vs "
        "trips.txt '10T0001C1', 838 of 854 routes), so the raw lookup misses and TRP_024 has nothing to "
        "report. MobilityData trims and is right about the blocks; the gap is owned by the whitespace "
        "fault, which DQ_016 declares with identity_whitespace_fields and cross_file_analysis: unreliable. "
        "The earlier claim that TRP_002 disagreed was withdrawn in #169: it is suppressed as a whitespace "
        "derivative, not silent. Elsewhere the counts match one to one (23 feeds) or we count per trip "
        "where MobilityData counts per block (mdb-3233 7/2, mdb-782 9/2, tdg-83634 1,859/203). Since "
        "2026-10-13 TRP_024 compares vehicle modes, not raw codes: 3 vs 715 or 204 vs 712 is one bus "
        "and no longer a finding, while MobilityData still treats extended codes as UNRECOGNIZED and "
        "flags them, so it reports more on such blocks by design.",
    ),
    "transfer_distance_too_large": (
        "structural-fault-owns-it",
        "mdb-1291 and tfs-413, 961 findings each and the two feeds are the same content. The number is exact: "
        "the feed has 70,960 transfers and 961 of them name a to_stop_id that does not exist in stops.txt at "
        "all. Across the 69,999 transfers whose endpoints both resolve, the largest distance is 0.79 km - "
        "nothing is remotely too far. MobilityData computes a distance against a stop it cannot find; we report "
        "the broken reference through TRF_003, which fires on both feeds with 1,926 findings, and decline the "
        "distance because there is nothing to measure. TRF_003 declares TRF_011 in its blocks, so the "
        "suppression is deliberate.",
    ),
    "missing_feed_contact_email_and_url": (
        "structural-fault-owns-it",
        "mdb-1080 and mdb-3235. Both have a feed_info.txt with more than one row - ten and twenty-five "
        "respectively - and MobilityData evaluates each row, so it reports the rows that carry neither contact "
        "field. The first row of each has contact details, which is what FIN_018 reads. FIN_015 fires on both "
        "feeds and names the real fault: feed_info.txt is defined as a single-row file, and reading past row "
        "one would mean treating a malformed file as if its shape were legitimate.",
    ),
    "same_route_and_agency_url": (
        "scope-difference",
        "tld-4477, 3,564 findings, one per route. Every route_url in the feed does equal some agency_url - but "
        "not the url of the route's own agency. The references are sound: agency.txt defines 74 agencies and "
        "all 58 agency_ids used by routes exist. RTS_020 compares a route against its own agency and is "
        "therefore right to stay silent; MobilityData compares against the set of agency urls. A publisher "
        "reusing one portal url across a 74-operator regional feed is ordinary, so widening our comparison "
        "would turn a common pattern into 3,564 findings.",
    ),
    "invalid_input_files_in_subfolder": (
        "aggregation",
        "MobilityData reports the archive layout once per feed; ARC_024 reports it per file, "
        "so the median ratio is 9 and rises with the file count. Same fact, different unit.",
    ),
    "transfer_distance_above_2_km": (
        "aggregation",
        "Run 22: tdg-84001 MD 14 / A 22, mdb-2393 MD 32 / A 44, mdb-1078 MD 14 / A 6, tfs-789 MD 69 / A 57. "
        "Not a threshold difference: both sides use 2 km and haversine. MobilityData splits the distance into "
        "two codes and counts rows - above_2_km covers only 2-10 km rows and transfer_distance_too_large covers "
        "rows beyond 10 km - while TRF_011 reports both bands under one rule, once per stop pair. Recomputing "
        "transfers.txt and stops.txt with that model reproduces MobilityData exactly on the three reachable "
        "feeds (14 rows / 8 pairs over 10 km; 32 rows / 12 over 10 km; 14 rows spread over 5 pairs / 1 over "
        "10 km). Ours is higher when a feed has pairs beyond 10 km and lower when a pair repeats across rows, "
        "so the ratio depends on the feed and neither direction is a defect.",
    ),
    "stop_time_timepoint_without_times": (
        "aggregation",
        "Median ratio 0.50 in the baseline corpus: STM_047 emits one finding per affected "
        "stop_time row and names the missing field(s); MobilityData reports arrival and "
        "departure omissions separately when both are absent on the same row. Rows with "
        "only one omission therefore have a one-to-one comparison, so the aggregate ratio "
        "depends on the corpus mix.",
    ),
    "stop_without_zone_id": (
        "aggregation",
        "Median ratio 0.23. STP_033 dedups by stop_id; MobilityData reports per fare rule that "
        "touches the stop, so one zoneless stop appears once for us and several times for them.",
    ),
    "same_stop_and_route_url": (
        "aggregation",
        "Median ratio 0.05. STP_035 reports the stop once; MobilityData reports each "
        "stop-route pair sharing the url.",
    ),
    "same_stop_and_agency_url": (
        "aggregation",
        "Median ratio 0.14, same shape as same_stop_and_route_url: we report the stop, they "
        "report the pairing.",
    ),
    "feed_info_lang_and_agency_lang_mismatch": (
        "aggregation",
        "Median ratio 0.01. AGN_013 states the mismatch once for the feed; MobilityData "
        "repeats it per agency row.",
    ),
    "service_window_outside_feed_period": (
        "aggregation",
        "578 of the 688 md_mapped_over rows (run 32311885577): the median analyzer/MD count was "
        "exactly 2.00 because CAL_014 and CAL_019 both mapped to this code and both deduped by "
        "service_id. CAL_019 and XFL_011 were retired on 2026-10-11; CAL_014 is now the sole "
        "carrier, so later runs should converge to 1:1.",
    ),
    "trip_with_shape_dist_traveled_but_no_shape_distances": (
        "aggregation",
        "135 of the 366 md_mapped_under rows and the largest volume gap in either class: "
        "MobilityData 1,961,415 findings against our 57,476, a ratio of 34 to 1. That is the "
        "trips-per-shape ratio. SHP_030 dedups by shape_id because the defect lives in "
        "shapes.txt - the fix is to add distances to one shape, not to edit every trip that "
        "uses it. Ours is the more actionable presentation; theirs is not wrong, just per-trip.",
    ),
    "unused_shape": (
        "md-implementation-limit",
        "mdb-305, 13 findings, and every one is wrong on the feed as written. shapes.txt defines 22 distinct "
        "shape_ids and trips.txt references exactly the same 22 - the sets are identical, including '0sbu' and "
        "'g4f7' which MobilityData names. Three alternative explanations were tested and eliminated: no trip "
        "lacks stop_times (255 of 255 have them, so no cascade from unused_trip), no shape_id on either side "
        "carries surrounding whitespace that would defeat an exact match, and the archive holds one shapes.txt "
        "at the root with no wrapper. Their own definition is 'all records defined by shapes.txt should be used "
        "in trips.txt', which this feed satisfies. SHP_018 is right to stay silent.",
    ),
    "unsorted_stop_times": (
        "md-implementation-limit",
        "mdb-1806, 45 findings, and the file is correctly sorted. stop_times.txt carries a blank line between "
        "every single data row, and the data itself is clean: 1,750 non-empty rows, 48 trips in contiguous "
        "blocks with no trip split across the file, and stop_sequence strictly increasing inside every one of "
        "them. MobilityData's sample cites rows 155-229 for BLUWD09, roughly double our numbering, which is "
        "what happens when the blank lines are counted as rows - their adjacency check then sees a row with no "
        "trip_id between every pair. Our parser drops empty rows, so STM_036 reads the file as it is. "
        "Separately worth noting: we report a comma-only row via ARC_018 but say nothing about a wholly blank "
        "line, which is its own inconsistency.",
    ),
    "service_window_outside_feed_period": (
        "structural-fault-owns-it",
        "mdb-3155. feed_info.txt is written with a space after every comma, so feed_start_date reads "
        "' 20260301' and feed_end_date ' 20281204'. CAL_014 needs both endpoints as dates to "
        "compare a service window against them, and a value with a leading space is not one. DQ_016 fires on "
        "this feed and names the real defect. The comparison MobilityData makes is correct - the window does "
        "run 25 to 27 days past the feed period - but it is downstream of a lexical fault we already report.",
    ),
    "feed_expiration_date7_days": (
        "structural-fault-owns-it",
        "mdb-2026, same shape as service_window_outside_feed_period and on the same axis. feed_info.txt is "
        "comma-space separated, so feed_end_date reads ' 20250819' and FIN_010/FIN_019 have no parseable date "
        "to compare against today. DQ_016 fires, and so does FIN_008 on the ' planning@wavetransit.com' in the "
        "same row - the whitespace is reported twice under its own name. Note the feed expired a year before "
        "the run date, so CAL_009 and CAL_013 do report the expiry from the calendar side. Since 7e4a32dd the "
        "validity window uses the trimmed date and FIN_010 fires on mdb-2026 (re-run 2026-10-13), so this "
        "entry now covers mdb-3235 only: feed_info.txt has 25 rows and MobilityData judges row 17; FIN_015 "
        "reports the multi-row fault.",
    ),
    "stop_time_with_arrival_before_previous_departure_time": (
        "structural-fault-owns-it",
        "mdb-2366. MobilityData compares each row against the previous one and reports 168 violations, citing "
        "pairs such as row 45701 against row 40169 - more than five thousand rows apart. STM_036 fires on this "
        "feed: the file is not sorted by trip_id and stop_sequence, so 'the previous row' is not the previous "
        "stop. The time comparison is downstream of an ordering fault we already report, and running it on "
        "unsorted input would produce findings about pairs that are not adjacent in the trip.",
    ),
    "invalid_url": (
        "tolerance-by-design",
        "Sixteen rows, every value populated and every one parsing cleanly - checking mattered, because the "
        "empty-optional pattern I expected was not what was there. The stop_url cluster carries 'http://167', "
        "'http://426', 'http://205', which the url crate resolves through the legacy integer form to "
        "0.0.0.167 and friends. The agency_url cluster carries a doubled scheme, underscored hosts, "
        "'http://localhost' and a typo TLD. All satisfy the spec sentence: a fully qualified URL with a "
        "scheme and correctly escaped special characters. MobilityData additionally judges the host to be "
        "implausible; we do not, except for the doubled scheme, which has one unambiguous signature and is "
        "now rejected. The rest stay accepted on purpose: AGN_003 is Kritik+Spec and therefore an R1 publish "
        "blocker, so a false positive there rejects a valid feed. Underscored hosts exist on intranets, "
        "single-label hosts are legal, and TLD validation needs a maintained list that would reject new TLDs. "
        "#144 removed an is_ascii() gate from url_strict_ok for the same asymmetry; a general host-shape "
        "check risks reintroducing it.",
    ),

    "overlapping_frequency": (
        "md-implementation-limit",
        "Run 38363983999: mdb-3122 in md_mapped_over, MD 2 / FRQ_011 4. Trip 205755_7563 has five "
        "frequencies rows; row 3 (06:41-19:33) covers the other four (13:48-14:48, 14:52-15:36, "
        "16:11-18:29, 18:06-19:32). MobilityData sorts by start_time and compares adjacent pairs "
        "only, so it sees 3/4 and 6/7. FRQ_011 tracks the running maximum end_time and reports every "
        "period that starts inside an earlier one, which is what the spec sentence 'must not overlap' "
        "asks for. All four of ours are real overlaps; theirs is a lower bound.",
    ),
    "unusable_trip": (
        "structural-fault-owns-it",
        "Run 38363983999: mdb-2653 in md_mapped_under, MD 955 / STM_033+XFL_002 881. Trimmed ids give "
        "696 trips with no stop_times and 259 with one; XFL_002 matches the 696 exactly. The missing "
        "74 are single-stop trips whose trips.txt trip_id carries a trailing space that stop_times.txt "
        "does not ('1004D17125C8b ' vs '1004D17125C8b'). Identities stay raw (#85, user decision "
        "2026-09-18), so those trips have no stop_times on our side; their XFL_002 is declared at the "
        "trips.txt DQ_016 root as a whitespace derivative and STM_033 never sees them. MobilityData "
        "trims and joins. The gap is the documented cost of raw identities, owned by the whitespace "
        "fault that DQ_016 reports; OPR_006 still counts all 259.",
    ),
    "fare_transfer_rule_with_forbidden_transfer_count": (
        "tolerance-by-design",
        "Run 38363983999: mdb-3115 in md_mapped_missing, MD 1 / FTR_010 0. Its single row leaves "
        "both from_leg_group_id and to_leg_group_id empty and sets transfer_count=2. MobilityData "
        "allows transfer_count only when both ids are present and equal (FareTransferRuleTransferCount"
        "Validator checks hasFromLegGroupId/hasToLegGroupId), so two empty ids count as unequal. The "
        "spec text forbids it only if from_leg_group_id 'does not equal' to_leg_group_id and requires "
        "it if they are equal; an empty id is a wildcard for all leg groups, and two empty values are "
        "equal on a plain reading. The norm is ambiguous for this case, so FTR_010 and FTR_009 both stay "
        "silent rather than reject a valid global transfer row. The case where only one id is empty "
        "is unambiguous (spec and MD agree) and FTR_010 fires on it since this run.",
    ),

    "missing_required_file": (
        "tolerance-by-design",
        "In the full-catalog run 33 of the 34 feeds carrying this code also emit ARC_024, and "
        "none emit ARC_004. Those feeds wrap the whole GTFS in one folder. MobilityData refuses "
        "to look inside and calls agency.txt and stop_times.txt missing; detect_wrapped_root "
        "accepts the folder as the root, so the files are present for us and the publisher gets "
        "a full report instead of zero analysis. The divergence is the tolerance working as "
        "designed (see docs/rules/ARC/ARC_024.md), not an ARC_004 gap. The 34th feed, mdb-2933, "
        "was a mapping gap and is fixed: MD named feed_info.txt, which is conditionally required "
        "and belongs to ARC_031. Measured in #145.",
    ),
    "missing_recommended_file": (
        "structural-fault-owns-it",
        "All 35 feeds carrying this code in the full-catalog run are archives we could not "
        "read as a usable GTFS feed, and every one of them names feed_info.txt. 24 are the "
        "wrapped-root population (MobilityData reports invalid_input_files_in_subfolder and "
        "refuses the folder). The other 11 are not GTFS feeds at all: mdb-6 holds a single "
        "directory entry, tdg-84076 and tdg-84073 hold nested ZIPs, mdb-3135 is a GitHub repo "
        "zip carrying .csv files, and 10 of the 11 emit ARC_004. Once the archive is "
        "structurally broken we report that fault and stop; adding 'a recommended file is also "
        "missing' would stack noise on a feed nobody can validate anyway. MobilityData reports "
        "both. Measured in #146.",
    ),
    "missing_calendar_and_calendar_date_files": (
        "tolerance-by-design",
        "All 33 feeds carrying this code are the same wrapped-root population as "
        "missing_required_file, and none emit ARC_008. Same cause, same decision.",
    ),
    # ── mdb-1077 (OpenOV) against MobilityData 8.0.1, 2026-11-25 ─────────────
    "duplicate_route_name": (
        "scope-difference",
        "RTS_019 compares route names case-insensitively (rule card decision); MobilityData "
        "compares them exactly. mdb-1077: all 53 MobilityData pairs are ours too; the one extra "
        "pair is 165823 'Lochem West - Station' / 165940 'Lochem west - Station', which riders "
        "see as the same name.",
    ),
    "fast_travel_between_far_stops": (
        "tolerance-by-design",
        "STM_061 uses a 120 km/h bus limit where MobilityData uses 150 (user decision "
        "2026-11-13), and groups trips by route, direction and stop pair. mdb-1077: the trip "
        "counts in our 101 notices sum to 2,949 against MobilityData's 2,623 trip notices; the "
        "stricter limit is expected to add trips.",
    ),
    # ── MobilityData 9.0.1, corpus run32 (46957073005), 2026-12-03 ─────────────────
    "duplicate_trips": (
        "scope-difference",
        "MobilityData 9.0 compares the service_id string; TRP_036 compares active service days and counts "
        "only days from the validation date on (4ba904cc4), and treats frequencies.txt trips as copies only "
        "when their windows overlap. run32: 492 feeds both, 269 MD-only (past shared days, frequency "
        "templates), 189 ours-only (different service_ids running on the same days, e.g. jbda-chitetsu "
        "'土日祝'/'指' 47 shared days). MD reports each copy, TRP_036 one feed summary.",
    ),
    "parent_station_missing_timezone": (
        "scope-difference",
        "MobilityData warns whenever a child location has stop_timezone and its station has none. STP_049 "
        "reports only when the written zone is really ignored, i.e. the inherited zone differs (card, user "
        "decision 2026-11-30). run32: 3 MD feeds; mdb-1026 (IDFM) children say Europe/Paris, the agency is "
        "Europe/Paris, so nothing is ignored and STP_049 stays silent.",
    ),
    "translation_unknown_field_name": (
        "scope-difference",
        "run32: the 8 MD-only feeds (jbda-mie-kotsu-*) translate GTFS-JP fields such as trips.jp_trip_desc. "
        "MobilityData does not know the GTFS-JP extension; TRN_002 accepts the fields of the active profile.",
    ),
    "too_many_consecutive_stop_times_with_same_time": (
        "scope-difference",
        "MobilityData counts runs of more than five consecutive stop_times with the same time per occurrence, "
        "after interpolating empty times; STM_053 counts runs of three or more per route and does not invent "
        "times. Curitiba (mdb-3225, MD 67,617): every one of its 69,843 trips starts and ends at the same "
        "time with empty times between, which MobilityData fills with one value; we report the same defect "
        "as STM_029 (trip duration 0 s) on all 69,843 trips.",
    ),
    "transfer_walking_speed_too_fast": (
        "tolerance-by-design",
        "Same 2 m/s bound. MobilityData 9.0 also warns on min_transfer_time=0 at any distance above 0; "
        "TRF_020 treats 0 as an instant transfer and reports it only beyond 100 m (50 s at 2 m/s). Local "
        "corpus 12-03: of 168k rows with 0 s, 82k are under 20 m (same-platform transfers) and ~6.2k "
        "beyond 100 m (mdb-2898: 0 s for 428 m). run32 (before the 0 s branch): 92 of 117 MD feeds also "
        "got TRF_020; MD-only feeds were 0 s rows such as mdb-1031 (236 m, 0 s ×1,483).",
    ),
    "translation_unknown_field_value": (
        "aggregation",
        "Same defect as TRN_016 (88 of 88 MD feeds also get TRN_016 in run32); MobilityData reports each "
        "translation row, TRN_016 one summary per feed, so our count is lower by design.",
    ),
    "stops_too_close": (
        "scope-difference",
        "MobilityData reports every pair of stops (location_type 0) under 2 m, including two platforms of "
        "the same station. STP_016/017 skip siblings under one parent_station on purpose (VBB: 88% of near "
        "pairs were sibling platforms, card 2026-07-24), and STP_017's threshold is stop_too_close_m (5 m), "
        "so we also report 2-5 m pairs MobilityData does not. run32: 1,351 of 1,470 MD feeds also get "
        "STP_016/017; the 8 MD-only feeds available locally are all sibling pairs (MobilityData's own "
        "reimplementation on 826 local feeds: 20,563 sibling pairs, 25,551 non-sibling).",
    ),
    "stations_too_close": (
        "scope-difference",
        "Same decision as stops_too_close for stations (location_type 1). run32: 192 of 192 MD feeds also "
        "get STP_016/017; the count differs because MobilityData reports each pair and our thresholds differ.",
    ),
    "stop_too_close_to_non_parent_station": (
        "scope-difference",
        "MobilityData reports a stop near a station that is not its parent. We split this across STP_046/047 "
        "(parent links) and STP_016/017/029 (distance). run32: every one of the 238 MD feeds gets at least "
        "one of these rules; the counts are not comparable one to one.",
    ),
    "child_stop_far_from_parent_station": (
        "tolerance-by-design",
        "STP_029 reports a child stop more than 150 m from its parent station; MobilityData warns at 1 km. "
        "run32: all 93 MD feeds also get STP_029, so we report more by design (STP_051 duplicate removed).",
    ),
    "child_stop_too_far_from_parent_station": (
        "tolerance-by-design",
        "Same STP_029 threshold decision as child_stop_far_from_parent_station (150 m against MobilityData's "
        "larger bound).",
    ),
    "stop_too_far_from_shape": (
        "tolerance-by-design",
        "SHP_012 reports one notice per shape with its far stops; MobilityData one per "
        "(shape, stop). Rail routes use 200 m instead of 100 m (rule card: station coordinates "
        "sit on the platform or building, the shape on the track). mdb-1077 with the CLI "
        "uncapped: 845 shapes, 1,244 (shape, stop) pairs against MobilityData's 1,251; of its "
        "1,000 sample pairs we lack 17, all route_type 2 at 102-184 m.",
    ),
}


def classify_mapped_divergence(code: str) -> tuple[str, str]:
    """Why a correctly mapped code still diverges, when we have decided that it may."""
    return MAPPED_DIVERGENCE_DECISIONS.get(
        code, ("unreviewed", "No decision recorded for a mapped divergence on this MD code.")
    )


# ── Spec checks with NO EQUIVALENT in MobilityData v8.0.1 ────────────────
#
# This is the list sought by #165 and it deserves one thing: to have been **searched before
# being claimed**. Each item below was searched by concept in MD's PUBLISHED 200-code catalog
# and no equivalent was found. A code's absence from our parity table is NOT evidence (#57 lesson);
# what is searched here is MD's own catalog.
#
# ⚠️ This list does not say "we are better". It only says "this check has no equivalent in MD";
# whether the check itself is correct is a separate question answered in the rule cards.
# ── DERIVATIVE codes produced by MD's ARC_034 rows ───────────────────────────
#
# `mdb-1003`/`mdb-1004` repeat the header row as data. We produce ONE structural finding with
# `ARC_034` and SKIP the row; MobilityData treats the row as data and emits one error per field —
# `invalid_date`, `invalid_integer`, `invalid_float`, `invalid_timezone`, `invalid_time`.
# Nine of the 15 `md_mapped_missing` rows in run 7 were exactly this.
#
# 🔴 This is NOT BLINDNESS, but a deliberate decision written on the `ARC_034` card: "one
# structural defect, otherwise it becomes dozens of field errors" (`ARC_018` precedent).
# Naming the source of the code is better than reporting the same row nine times under different names.
ARC034_DERIVATIVE_MD_CODES: frozenset[str] = frozenset({
    "invalid_date", "invalid_integer", "invalid_float", "invalid_timezone", "invalid_time",
})

# TRF_016 and TRN_008 left this list on 2026-10-13: in run 38363983999, MD `duplicate_key`
# (transfers, trip-context key; mdb-2661 117=117) and `missing_required_field`
# (translations::translation) report the same phenomenon — they are now mapped through `_ctx`.
NO_MD_EQUIVALENT: dict[str, str] = {
    "ARC_032": "Alan değerinde HTML etiketi/kaçış dizisi. Katalogda 'html' geçen tek bir kod yok.",
    "ARC_013": "CSV ayrıştırma hatası. MD'nin `csv_parsing_failed`'i onların ayrıştırıcısının durmasıdır (tırnak hatası → ARC_033'e eşli; ya da 4096 karakter alan sınırı, mdb-982) ve aynı feed'i biz okuyoruz — MAPPED_DIVERGENCE_DECISIONS'ta kayıtlı. Bizim ARC_013'ümüz gerçek bir ayrıştırma hatasıdır; ikisini eşlemek onların ayrıştırıcı sınırını bizim körlüğümüz gibi gösterirdi.",
    "ARC_034": "Başlık satırı veri satırı olarak tekrarlanmış. MD katalogunda karşılığı yok; onların tarafında bu kusur `unexpected_enum_value` ve `invalid_timezone` gibi TÜREV bulgulara dağılır ve asıl sebep hiç söylenmez (#168).",
    "ATR_009": "attributions.txt'te route_id/trip_id/agency_id birlikte kullanılmış. MD'nin `attribution_without_role`'ü ROL yokluğunu ölçer, hedef alanların çakışmasını değil.",
    "STM_049": "Gece yarısı sonrası kalkışın 00:xx yazılması. MD'nin `timeframe_start_or_end_time_greater_than_twenty_four_hours`'ı timeframes.txt içindir ve TERS yönü ölçer.",
    "FRQ_012": "exact_times=1 iken end_time headway sınırına denk geliyor. `overlapping_frequency` ve `start_and_end_range_equal` farklı olgulardır.",
    "TRF_022": "1-to-n devamlılıkta devam seferlerinin service_id'leri çelişiyor. MD'nin in-seat kodları rota MODUNU ve durak konumunu ölçer, takvim tutarlılığını değil.",
    "TRF_023": "n-to-1 devamlılıkta gelen seferlerin service_id'leri çelişiyor. TRF_022 ile aynı gerekçe.",
    "TRN_011": "field_name çevrilebilir bir içerik türüne benzemiyor (ad/desc/url/email/phone/headsign sezgisi). MD'nin üç çeviri kodu table_name'i, kayıt referansını ve boş olması gereken alanı ölçer; hangi ALANLARIN çevrilebilir olduğunu hiçbiri denetlemez.",
    "TRN_015": "record_id ve field_value ikisi de boş. MD'nin `translation_unexpected_value`'su TERSİNİ ölçer (dolu olmamalıyken dolu).",
    "STM_060": "Aynı seferde geojson bölgesi + zaman penceresi + pickup/drop_off eşzamanlı örtüşmesi. Spec bunu yasaklar; MD'de kod yok ve bizde de geometri saklanmadığı için kapsam sınırlıdır.",
    "ARC_036": "ZIP girdisinin akış görünümü (data-descriptor bayrağı + descriptor kaydı) merkez diziniyle çelişiyor. MD katalogunda ZIP çerçeve tutarlılığını denetleyen kod YOK; MD bu arşivlerde bulgu üretmek yerine ÇÖKER (`GtfsInput.hasSubfolderWithGtfsFile` akış okuyucusu `ZipException` fırlatır, doğrulama hiç başlamaz — `tdg-81618` ve `mdb-2607` 15. koşumda böyle düştü). Çökme bir kod değildir, dolayısıyla eşlenecek karşılık da yoktur.",
}


def classify_divergence(code: str) -> tuple[str, str]:
    """The one call any parity consumer should make before reporting a divergence.

    Three ledgers now live in this module — ``BY_DESIGN``, ``UNMAPPED_DECISIONS`` and
    ``MAPPED_DIVERGENCE_DECISIONS``. They were written at different times for different
    shapes of divergence, but from a consumer's side they answer one question: has this
    difference already been judged, and why?

    Ask through here rather than reading a single table. The full-catalog benchmark
    (#146) loaded only ``MAP`` and ``AGG_RULES``, so it never saw ``BY_DESIGN`` and
    re-reported **74% of an already-adjudicated backlog as fresh blindness** — 4,220 of
    5,714 rows, including 782 feeds of ``non_ascii_or_non_printable_char`` whose reasoning
    had been on record since 2026-07-03. A ledger a consumer does not read is not a ledger.
    """
    for source, table in (
        ("by-design", BY_DESIGN),
        ("mapped-divergence", MAPPED_DIVERGENCE_DECISIONS),
        ("unmapped", UNMAPPED_DECISIONS),
    ):
        entry = table.get(code)
        if entry is None:
            continue
        # BY_DESIGN stores a bare reason; the other two store (decision, reason).
        return (source, entry) if isinstance(entry, str) else (f"{source}:{entry[0]}", entry[1])
    return ("unreviewed", "No decision recorded for this MD code in any parity ledger.")


    # ── Analyzer-side ledger ────────────────────────────────────────────────────
#
# The three ledgers above are keyed by MD CODE and read by `classify_divergence()`.
# The other direction of divergence — "we claim a Spec violation and MobilityData is
# silent" — is keyed by RULE IDENTITY, with its verdicts in `fp_adjudication.tsv`.
# No consumer was reading that file.
#
# 🔴 This was an exact repeat of result #146: although ALL 251 rows had been adjudicated,
# every run reported them as "unreviewed". A ledger nobody reads is not a ledger.

_FP_LEDGER = Path(__file__).resolve().parent / "fp_adjudication.tsv"

# Whether a verdict CLOSES a divergence depends on WHAT THE VERDICT CLAIMS.
#
# Settling verdicts describe a PERMANENT state: "we are correct, they are narrower"
# (TRUE_POSITIVE), "the mapping points to the wrong code" (MAPPING_ARTIFACT), or
# "the root cause is another rule" (CASCADE_*). These remain valid on the next run.
#
# Non-settling verdicts claim a CHANGE: `FALSE_POSITIVE_FIXED` means "we changed the rule
# so it would not do this". If the rule still fires, that is a REGRESSION and must remain
# visible — suppressing it hides exactly what the gate exists to catch.
SETTLING_VERDICTS = frozenset({
    "TRUE_POSITIVE",
    "MAPPING_ARTIFACT",
    "SPLIT_VERDICT",
    "CASCADE_NOT_SUPPRESSIBLE",
    "SUPPRESSED_SINCE",
    # The following three were added in #166. All describe a PERMANENT state — a threshold/unit
    # difference, a narrow condition documented by MD itself, or their parser boundary —
    # so they remain valid on the next run and CLOSE the divergence.
    "SCOPE_DIFFERENCE",
    "AGGREGATION",
    "MD_IMPLEMENTATION_LIMIT",
    "THRESHOLD_DIFFERENCE",
    "DISJOINT",
    # `FIX_CONFIRMED` was added in #171 and ENDS THE WATCH, not the finding.
    # `FALSE_POSITIVE_FIXED` is deliberately regression-sensitive: it claims a fix and keeps
    # rows visible until a run proves it. Once proven, that watch ends — keeping it would create
    # noise after the gate no longer catches what it was meant to catch. This verdict is written
    # ONLY after the feed NAMED in the verdict has been measured and reached the expected value,
    # and it carries that measurement. The rule's REMAINING findings are not covered by this
    # verdict; they deserve their own verdict.
    "FIX_CONFIRMED",
})
REGRESSION_SENSITIVE_VERDICTS = frozenset({
    "FALSE_POSITIVE_FIXED",
    "DERIVATIVE_FIXED",
    "DUPLICATE_FIXED",
    "NOT_ADJUDICATED",
})


@lru_cache(maxsize=1)
def _fp_verdicts():
    """rule_id → (verdict, run_id, reasoning).

    If the same rule was adjudicated in multiple runs, the verdict from the MOST RECENT run
    applies: the rule may have changed in the meantime, and an old verdict concerns old behavior.
    """
    out = {}
    # 🔴 A MISSING LEDGER MUST NOT FAIL SILENTLY. This used to say `return {}`, and run
    # 32290410755 published 14,980 adjudicated rows as fresh divergences precisely because of
    # this line: the ledger path was resolved incorrectly, the file was missing, the function
    # returned an empty dictionary, and no consumer understood the difference. The ledger is
    # versioned in the repository — its ABSENCE is always a failure, never "no verdict".
    # Crashing is cheaper than publishing a wrong number.
    if not _FP_LEDGER.exists():
        raise FileNotFoundError(
            f"Hüküm defteri bulunamadı: {_FP_LEDGER}. Bu dosya repoda versiyonludur; "
            f"yolu yanlış çözülüyorsa bu bir araç arızasıdır. Boş defterle devam "
            f"etmek, yargılanmış her sapmayı taze göstermek demektir."
        )
    with _FP_LEDGER.open(encoding="utf-8", newline="") as fh:
        for row in csv.DictReader(fh, delimiter="\t"):
            rid = (row.get("rule_id") or "").strip()
            if not rid:
                continue
            run = (row.get("run_id") or "").strip()
            verdict = (row.get("verdict") or "").strip()
            prev = out.get(rid)
            # 🔴 "Last one wins" is WRONG ON ITS OWN. `NOT_ADJUDICATED` is NOT A VERDICT,
            # but a record that no verdict was given — usually added when a rule's NEW
            # subcase is found. Letting it overwrite an older real verdict would revoke
            # a decision already made. `AGN_003` is exactly this case:
            # run 31934698855 has TRUE_POSITIVE, while run 31981225727 has NOT_ADJUDICATED
            # for a dual-schema subcase. They are not two answers to the same question.
            if verdict == "NOT_ADJUDICATED" and prev is not None:
                continue
            if prev is not None and prev[0] != "NOT_ADJUDICATED" and run <= prev[1]:
                continue
            out[rid] = (verdict, run, (row.get("reasoning") or "").strip())
    return out


def classify_analyzer_divergence(rule_id: str):
    """Analyzer-side counterpart of `classify_divergence`.

    Returns ``("adjudicated:<verdict>", gerekçe)`` ya da ``("unreviewed", sebep)``.
    Verdicts with suffixes such as `CASCADE_ROOT_ARC_012` match by prefix.
    """
    entry = _fp_verdicts().get(rule_id)
    if entry is None:
        # `NO_MD_EQUIVALENT` is also a verdict: "MD is silent because this check DOES NOT
        # EXIST in its catalog" is a permanent state and CLOSES the divergence. #165 recorded
        # these 17 decisions with reasons, but no consumer read them — in run 32290410755 all,
        # including TRP_019/ARC_033/ARC_032/FRQ_012, appeared unreviewed in the
        # `analyzer_spec_unmapped` bucket. A ledger nobody reads is not a ledger.
        no_equiv = NO_MD_EQUIVALENT.get(rule_id)
        if no_equiv is not None:
            return ("adjudicated:NO_MD_EQUIVALENT", no_equiv)
        return ("unreviewed", "No verdict recorded for this rule in fp_adjudication.tsv.")
    verdict, run, reason = entry
    if verdict in SETTLING_VERDICTS or verdict.startswith("CASCADE_ROOT_"):
        return (f"adjudicated:{verdict}", f"run {run}: {reason}")
    return ("unreviewed",
            f"Verdict {verdict} (run {run}) claims a change was made; a fresh "
            f"occurrence is a regression and stays visible. {reason}")


def is_adjudicated(code: str) -> bool:
    """True when a divergence on this MD code has a recorded decision behind it."""
    return classify_divergence(code)[0] != "unreviewed"


def resolve_mapping(
    code: str,
    notice: dict[str, Any] | None,
    fallback_rules: Iterable[str] = (),
) -> MappingResult:
    """Resolve one aggregate MD notice using its sample context.

    If samples identify a context, only the most specific matching candidate
    is used for each sample.  If the report has no usable context, the legacy
    fallback mapping is retained and the report says ``fallback``.  Unknown
    contexts are counted as unresolved so they cannot be mistaken for a clean
    mapping.
    """

    entries = CONTEXT_BY_CODE.get(code)
    fallback = tuple(fallback_rules)
    if not entries:
        return MappingResult(fallback, "static")

    samples = _sample_notices(notice)
    total_notices = _total_notices(notice)
    # sampleNotices is representative, not necessarily exhaustive.  If the
    # aggregate is larger than the visible sample, a single observed field
    # cannot safely explain the whole MD count.
    context_complete = total_notices is None or total_notices <= len(samples)
    if not samples or not any(_filename(s) or _field(s) or _entity(s, _filename(s)) for s in samples):
        return MappingResult(fallback, "fallback", context_complete=context_complete and bool(samples))

    rules: list[str] = []
    labels: list[str] = []
    unresolved = 0
    for sample in samples:
        matches = [entry for entry in entries if entry.matches(sample)]
        if not matches:
            unresolved += 1
            continue
        best = max(entry.specificity for entry in matches)
        for entry in matches:
            if entry.specificity == best:
                rules.extend(entry.analyzer_rules)
                if entry.label and entry.label not in labels:
                    labels.append(entry.label)

    # A report may contain samples from more than one field.  Keep all
    # candidate rules, but mark the result as mixed: aggregate counts from the
    # golden snapshot cannot be apportioned to those fields safely.
    unique_rules = tuple(dict.fromkeys(rules))
    if not unique_rules:
        return MappingResult(
            (),
            "unresolved-context",
            (),
            unresolved or len(samples),
            False,
        )
    kind = (
        "context-dependent"
        if len(labels) <= 1 and unresolved == 0 and context_complete
        else "context-mixed"
    )
    return MappingResult(unique_rules, kind, tuple(labels), unresolved, context_complete)


def context_rules() -> set[str]:
    return {rule for entry in CONTEXT_MAPPINGS for rule in entry.analyzer_rules}
