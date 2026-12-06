#!/usr/bin/env python3
"""Regression fixtures for the field-aware MobilityData parity audit."""

from __future__ import annotations

import importlib.util
import json
import re
import sys
import tempfile
import unittest
from pathlib import Path


HERE = Path(__file__).resolve().parent


def load_module(name: str, filename: str):
    spec = importlib.util.spec_from_file_location(name, HERE / filename)
    if spec is None or spec.loader is None:
        raise RuntimeError(f"could not load {filename}")
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


mapping = load_module("md_parity_mapping_test", "md_parity_mapping.py")
audit = load_module("md_parity_audit_test", "md_parity_audit.py")


class ContextMappingFixtures(unittest.TestCase):
    def test_md8_column_name_and_md9_field_name_read_the_same(self):
        # MobilityData 9.0 renamed `columnName` to `fieldName` in non_ascii_or_non_printable_char.
        self.assertEqual(mapping._field({"columnName": "stop_name"}), "stop_name")
        self.assertEqual(mapping._field({"fieldName": "stop_name"}), "stop_name")

    def test_md9_codes_are_mapped_or_left_in_md_only_on_purpose(self):
        mapped = {"duplicate_trips": "TRP_036", "parent_station_missing_timezone": "STP_049",
                  "translation_unknown_field_value": "TRN_016", "invalid_line_ending": "ARC_026"}
        for code, rule in mapped.items():
            self.assertIn(rule, audit.MAP[code])
        for code in ("child_stop_far_from_parent_station", "child_stop_too_far_from_parent_station"):
            self.assertEqual(audit.MAP[code], ["STP_029"])
        self.assertNotIn("deprecated_license_spdx_id", audit.MAP)
        # Proximity codes: station pairs are STP_016/017's 1↔1 comparison, not STP_047.
        self.assertEqual(audit.MAP["stations_too_close"], ["STP_016", "STP_017"])
        self.assertIn("STP_046", audit.MAP["stop_too_close_to_non_parent_station"])
        self.assertIn("STP_029", audit.MAP["stop_too_close_to_non_parent_station"])

    def test_same_generic_code_maps_by_file_and_field(self):
        fixtures = [
            (
                {"filename": "trips.txt", "fieldName": "direction_id", "fieldValue": "9"},
                ("TRP_005",),
            ),
            (
                {"filename": "transfers.txt", "fieldName": "transfer_type", "fieldValue": "9"},
                ("TRF_004",),
            ),
        ]
        for sample, expected in fixtures:
            with self.subTest(sample=sample):
                result = mapping.resolve_mapping(
                    "unexpected_enum_value",
                    {"sampleNotices": [sample]},
                    audit.MAP["unexpected_enum_value"],
                )
                self.assertEqual(result.analyzer_rules, expected)
                self.assertEqual(result.kind, "context-dependent")

    def test_route_type_value_range_selects_interop_rule(self):
        result = mapping.resolve_mapping(
            "unexpected_enum_value",
            {"sampleNotices": [{"filename": "routes.txt", "fieldName": "route_type", "fieldValue": "1501"}]},
            audit.MAP["unexpected_enum_value"],
        )
        self.assertEqual(result.analyzer_rules, ("RTS_030",))

        result = mapping.resolve_mapping(
            "unexpected_enum_value",
            {"sampleNotices": [{"filename": "routes.txt", "fieldName": "route_type", "fieldValue": "99"}]},
            audit.MAP["unexpected_enum_value"],
        )
        self.assertEqual(result.analyzer_rules, ("RTS_004",))

    def test_stm_056_is_no_longer_md_only(self):
        result = mapping.resolve_mapping(
            "decreasing_or_equal_stop_time_distance",
            {"sampleNotices": [{"filename": "stop_times.txt", "fieldName": "shape_dist_traveled"}]},
            audit.MAP["decreasing_or_equal_stop_time_distance"],
        )
        self.assertEqual(result.analyzer_rules, ("STM_056",))

    def test_unknown_context_is_visible(self):
        result = mapping.resolve_mapping(
            "unexpected_enum_value",
            {"sampleNotices": [{"filename": "new_extension.txt", "fieldName": "new_enum"}]},
            audit.MAP["unexpected_enum_value"],
        )
        self.assertEqual(result.analyzer_rules, ())
        self.assertEqual(result.kind, "unresolved-context")

    def test_partial_samples_do_not_claim_exact_generic_parity(self):
        result = mapping.resolve_mapping(
            "unexpected_enum_value",
            {
                "totalNotices": 10,
                "sampleNotices": [
                    {"filename": "trips.txt", "fieldName": "direction_id", "fieldValue": "9"}
                ],
            },
            audit.MAP["unexpected_enum_value"],
        )
        self.assertEqual(result.analyzer_rules, ("TRP_005",))
        self.assertEqual(result.kind, "context-mixed")
        self.assertFalse(result.context_complete)

    def test_unmapped_corpus_headings_have_explicit_adjudication(self):
        for code in [
            "feed_expiration_date30_days",
            "feed_valid_beyond_total_service_window",
            "start_and_end_range_equal",
            "unused_trip",
        ]:
            with self.subTest(code=code):
                classification, rationale = mapping.classify_unmapped(code)
                self.assertNotEqual(classification, "unreviewed")
                self.assertTrue(rationale)

    def test_every_ledger_is_reachable_through_one_call(self):
        """A parity consumer must be able to ask one question and see all three ledgers.

        The full-catalog benchmark read only `MAP` and `AGG_RULES`, never `BY_DESIGN`,
        and re-reported 74% of an already-adjudicated backlog as fresh blindness (#146).
        This pins each ledger to a representative code, so moving or dropping one is a
        test failure rather than a silently inflated finding count.
        """
        for code, expected_source in [
            ("non_ascii_or_non_printable_char", "by-design"),
            ("missing_required_file", "mapped-divergence"),
            ("feed_expiration_date30_days", "unmapped"),
        ]:
            with self.subTest(code=code):
                source, rationale = mapping.classify_divergence(code)
                self.assertTrue(
                    source.startswith(expected_source),
                    f"{code} should resolve via {expected_source}, got {source}",
                )
                self.assertTrue(rationale)
                self.assertTrue(mapping.is_adjudicated(code))

    def test_an_undecided_code_is_not_reported_as_adjudicated(self):
        source, rationale = mapping.classify_divergence("a_code_no_ledger_has_seen")
        self.assertEqual(source, "unreviewed")
        self.assertIn("No decision recorded", rationale)
        self.assertFalse(mapping.is_adjudicated("a_code_no_ledger_has_seen"))

    def test_by_design_lives_with_the_other_ledgers(self):
        """BY_DESIGN must stay in the mapping module, next to the tables it belongs with.

        It sat in `md_parity_audit.py` while the mapping module held the other two, which
        is why a new consumer that imported the mapping module still missed it.
        """
        self.assertGreater(len(mapping.BY_DESIGN), 20)
        # The fixtures load the mapping module twice under two names, so compare content
        # rather than identity; the point is that the audit reads this module's ledger.
        self.assertEqual(audit.BY_DESIGN, mapping.BY_DESIGN)
        for reason in mapping.BY_DESIGN.values():
            self.assertTrue(reason.strip(), "a BY_DESIGN entry without reasoning is a blind spot")

    def test_far_stop_speed_is_mapped_to_its_own_rule_not_to_the_consecutive_ones(self):
        """This test used to pin `fast_travel_between_far_stops` as a COVERAGE GAP.
        The rule was added in #168 (`STM_061`), so what is pinned changed — but the CORE
        protection stayed the same: the far-pair check cannot be given the neighboring
        checks (`STM_012`/`STM_014`) AS AN ALIAS.

        Why it matters: they measure different phenomena. In `run-32197267205`, 20 feeds
        reported far pairs and none reported consecutive pairs; an alias would have shown
        those 20 feeds as "already covered" and prevented the rule from being written.
        """
        self.assertEqual(audit.MAP.get("fast_travel_between_far_stops"), ["STM_061"])
        for consecutive in ("STM_012", "STM_014"):
            self.assertNotIn(
                consecutive,
                audit.MAP.get("fast_travel_between_far_stops", []),
                "far-pair checks must not alias a neighboring speed rule",
            )
        # It must have left the gap ledger: the rule now EXISTS.
        self.assertNotIn("fast_travel_between_far_stops", mapping.UNMAPPED_DECISIONS)

    def test_feed_expiration_30_day_parity_is_config_dependent(self):
        classification, rationale = mapping.classify_unmapped(
            "feed_expiration_date30_days"
        )
        self.assertEqual(classification, "config-dependent")
        self.assertIn("feed_info_expiry_warning_days=30", rationale)
        self.assertIn("7-day default", rationale)

        self.assertEqual(audit.MAP["same_stop_and_agency_url"], ["STP_034"])
        self.assertEqual(audit.MAP["same_stop_and_route_url"], ["STP_035"])
        self.assertEqual(
            audit.MAP["trip_with_shape_dist_traveled_but_no_shape_distances"], ["SHP_030"]
        )
        self.assertEqual(audit.MAP["single_shape_point"], ["SHP_006"])
        # MobilityData counts two states under one code -- already expired and expiring
        # soon -- while we keep them apart (FIN_010 / FIN_019), so the mapping goes to
        # both. Pinning it to FIN_019 alone turned 841 feeds into a false MISS: 837 of
        # them emit FIN_010 and none emits FIN_019, and MD's own samples show 839 of the
        # 841 are already past their feed_end_date (#146).
        self.assertEqual(
            audit.MAP["feed_expiration_date7_days"], ["FIN_010", "FIN_019"]
        )
        for code, rule in {
            "invalid_row_length": "ARC_012",
            "missing_required_file": "ARC_004",
            "missing_calendar_and_calendar_date_files": "ARC_008",
            "invalid_input_files_in_subfolder": "ARC_024",
            "stop_time_with_arrival_before_previous_departure_time": "STM_008",
            "stop_time_timepoint_without_times": "STM_047",
            "overlapping_frequency": "FRQ_011",
            "pathway_unreachable_location": "PTH_012",
            "missing_feed_info_date": "FIN_014",
            "more_than_one_entity": "FIN_015",
        }.items():
            with self.subTest(code=code):
                self.assertIn(rule, audit.MAP[code])

    def test_generic_context_mappings_do_not_collapse_to_one_rule(self):
        fixtures = [
            ("invalid_url", {"filename": "agency.txt", "fieldName": "agency_url"}, ("AGN_003",)),
            ("invalid_url", {"filename": "routes.txt", "fieldName": "route_url"}, ("RTS_005",)),
            ("invalid_date", {"filename": "calendar.txt", "fieldName": "end_date"}, ("CAL_004",)),
            ("number_out_of_range", {"filename": "frequencies.txt", "fieldName": "headway_secs", "fieldValue": 0}, ("FRQ_008",)),
        ]
        for code, sample, expected in fixtures:
            with self.subTest(code=code, sample=sample):
                result = mapping.resolve_mapping(code, {"sampleNotices": [sample]}, audit.MAP[code])
                self.assertEqual(result.analyzer_rules, expected)
                self.assertEqual(result.kind, "context-dependent")


class AuditFixture(unittest.TestCase):
    def test_fixture_run_keeps_context_and_aggregation_explicit(self):
        with tempfile.TemporaryDirectory() as tmp:
            base = Path(tmp)
            feed = base / "fixture"
            feed.mkdir()
            (feed / "md.json").write_text(
                json.dumps(
                    {
                        "notices": [
                            {
                                "code": "unexpected_enum_value",
                                "totalNotices": 2,
                                "severity": "ERROR",
                                "sampleNotices": [
                                    {"filename": "trips.txt", "fieldName": "direction_id", "fieldValue": "9"},
                                    {"filename": "transfers.txt", "fieldName": "transfer_type", "fieldValue": "9"},
                                ],
                            },
                            {
                                "code": "decreasing_or_equal_stop_time_distance",
                                "totalNotices": 1,
                                "severity": "ERROR",
                                "sampleNotices": [{"filename": "stop_times.txt", "fieldName": "shape_dist_traveled"}],
                            },
                        ]
                    }
                ),
                encoding="utf-8",
            )
            (feed / "golden.json").write_text(
                json.dumps(
                    {
                        "validation": {
                            "rule_counts": {
                                "TRP_005": {"count": 1, "severity": "LOW", "rule_class": "SPEC"},
                                "TRF_004": {"count": 1, "severity": "LOW", "rule_class": "SPEC"},
                                "STM_056": {"count": 1, "severity": "CRITICAL", "rule_class": "SPEC"},
                            },
                            "scores": {"overall": 1, "publish": 1},
                        }
                    }
                ),
                encoding="utf-8",
            )

            old_argv = sys.argv
            try:
                sys.argv = ["md_parity_audit.py", str(base)]
                audit.main()
            finally:
                sys.argv = old_argv

            rows = (base / "parity_all.csv").read_text(encoding="utf-8")
            self.assertIn("CONTEXT", rows)
            self.assertIn("context-mixed", rows)
            self.assertIn("STM_056", rows)
            self.assertNotIn(
                "decreasing_or_equal_stop_time_distance",
                (base / "parity_md_only.csv").read_text(encoding="utf-8"),
            )


class LedgerDriftGate(unittest.TestCase):
    """Ledger and mapping changes can SILENTLY alter published counts.

    The rule set has a card-consistency test, a drift gate, and a mutation-tested badge
    gate; the tool judging it had none of them (#159). This class PINS the shape of a
    decision or mapping — changing it is allowed, but not silently.

    🔴 The reason this gate exists is concrete: `transfer_with_invalid_trip_and_stop` and
    `transfer_with_invalid_trip_and_route` were recorded as `genuine-gap` in the ledger,
    and the decision was WRONG — the rules (`XFL_021`, `TRF_017`) already existed and fired.
    The wrong decision propagated into an issue and then into the roadmap.
    """

    # The vocabulary is NOT INVENTED; it is FROZEN from usage. Adding a new label is allowed —
    # but this list must also be updated, making the decision conscious. A label disappearing
    # from here is also a signal: the code carrying that decision was deleted.
    # 🔑 `genuine-gap` LEFT the vocabulary on 2026-08-19, and that is a success, not a gap:
    # the last real coverage gap in the ledger was `fast_travel_between_far_stops`, and it was
    # closed by adding `STM_061` in #168. If a new gap is recorded, add the label back here —
    # because the vocabulary is frozen from usage, that will be deliberate.
    UNMAPPED_LABELS = {
        "deprecated-md-only",
        "config-dependent", "context-dependent", "exact-parity",
        # 2026-12-06: `md-implementation-limit` left with csv_parsing_failed, now mapped to ARC_033.
        # 2026-11-13: an unmapped MD code whose cause other rules already report. `disjoint` left
        # with it: its only user, stop_has_too_many_matches_for_shape, was misjudged.
        "structural-fault-owns-it",
    }
    # 🔑 `analyzer-defect` and `not-adjudicated` were removed on 2026-10-13: the last defect
    # record (`inconsistent_route_type_for_block_id`) was closed by decision #169 A, and the
    # last open record (`invalid_color`, tfs-342) was adjudicated by reading the feed. Add them
    # back if a new defect record arrives.
    MAPPED_LABELS = {"tolerance-by-design", "structural-fault-owns-it", "md-implementation-limit", "scope-difference",
                      "config-dependent", "aggregation"}

    def test_ledger_labels_stay_within_the_frozen_vocabulary(self):
        """An unlabeled or unknown decision silently disappears from the counts."""
        for table, allowed, name in (
            (mapping.UNMAPPED_DECISIONS, self.UNMAPPED_LABELS, "UNMAPPED_DECISIONS"),
            (mapping.MAPPED_DIVERGENCE_DECISIONS, self.MAPPED_LABELS, "MAPPED_DIVERGENCE_DECISIONS"),
        ):
            used = set()
            for code, entry in table.items():
                with self.subTest(table=name, code=code):
                    self.assertIsInstance(entry, tuple, "decision must be (label, rationale)")
                    self.assertIn(entry[0], allowed, f"{code}: unknown label {entry[0]!r}")
                    self.assertGreater(len(entry[1]), 40, f"{code}: rationale is too short")
                    used.add(entry[0])
            self.assertEqual(used, allowed,
                             f"{name}: unused labels remain in the vocabulary: {allowed - used}")

    def test_a_mapped_code_is_never_labelled_a_coverage_gap(self):
        """A mapped code cannot be a COVERAGE GAP — the rule exists.

        If the rule exists but does not fire because of plumbing, that is a DEFECT
        (`analyzer-defect`), not a gap. Losing the distinction puts "rule to write" and
        "bug to fix" in the same bucket; `inconsistent_route_type_for_block_id` is the latter (#169).
        """
        for code, entry in mapping.MAPPED_DIVERGENCE_DECISIONS.items():
            with self.subTest(code=code):
                self.assertNotEqual(entry[0], "genuine-gap",
                                    f"{code} is mapped: it may be a defect, not a gap")

    def test_a_code_is_never_both_mapped_and_declared_a_gap(self):
        """A code declared a coverage gap CANNOT have a mapping — the two conflict.

        Exactly this conflict persisted for two codes for months and incorrectly opened #158.
        """
        for code, entry in mapping.UNMAPPED_DECISIONS.items():
            if entry[0] != "genuine-gap":
                continue
            with self.subTest(code=code):
                self.assertNotIn(
                    code, audit.MAP,
                    f"{code} is both 'genuine-gap' and mapped: a rule means it is not a gap",
                )
                self.assertFalse(
                    any(c.md_code == code for c in mapping.CONTEXT_MAPPINGS),
                    f"{code} is both 'genuine-gap' and context-mapped",
                )

    def test_classify_divergence_is_stable_for_known_codes(self):
        """These three codes land in three SEPARATE ledgers; a source-label mix-up shifts counts."""
        for code, expected_source in (
            ("non_ascii_or_non_printable_char", "by-design"),
            ("feed_expiration_date30_days", "unmapped:config-dependent"),
            ("this_code_does_not_exist_anywhere", "unreviewed"),
        ):
            with self.subTest(code=code):
                self.assertEqual(mapping.classify_divergence(code)[0], expected_source)

    def test_the_two_transfer_consistency_codes_are_mapped_not_gaps(self):
        """#158 regression: these two must never return as 'coverage gaps'."""
        for code, rule in (
            ("transfer_with_invalid_trip_and_stop", "XFL_021"),
            ("transfer_with_invalid_trip_and_route", "TRF_017"),
            ("pathway_dangling_generic_node", "PTH_019"),
        ):
            with self.subTest(code=code):
                self.assertIn(rule, audit.MAP.get(code, []),
                              f"{code} → {rule} mapping was lost")

    def test_the_analyzer_side_ledger_is_actually_consulted(self):
        """#163: `fp_adjudication.tsv` hiçbir tüketici tarafından okunmuyordu.

        Although all 251 rows had been adjudicated, they appeared fresh on every run —
        an exact repeat of #146 (`BY_DESIGN` lived in a module that was not loaded).
        """
        self.assertGreater(len(mapping._fp_verdicts()), 50, "ledger was read as empty — investigate the query first")
        self.assertEqual(mapping.classify_analyzer_divergence("ARC_030")[0], "adjudicated:TRUE_POSITIVE")
        self.assertEqual(mapping.classify_analyzer_divergence("ZZZ_999")[0], "unreviewed")

    def test_a_fixed_verdict_does_not_hide_a_regression(self):
        """"Düzelttik" bir GEÇMİŞ iddiasıdır; sonraki koşum onu SINAR.

        `FALSE_POSITIVE_FIXED` taşıyan bir kural yine ateşliyorsa bu görünmelidir —
        bastırmak, kapının yakalamak için var olduğu şeyi gizler. Nöbeti sonlandırmanın
        TEK yolu `FIX_CONFIRMED`'dir ve o da ölçüm ister (aşağıdaki test).
        """
        for verdict in mapping.REGRESSION_SENSITIVE_VERDICTS:
            self.assertNotIn(verdict, mapping.SETTLING_VERDICTS,
                             f"{verdict} claims a change and cannot CLOSE the divergence")
        # The example comes from a rule whose watch is STILL ACTIVE. `FIN_002` was this test's
        # example and closed the watch in run 32290410755 (mdb-912 still fires, as it should)
        # — updating the example follows the EXAMPLE of the principle, not the principle itself.
        still_watched = [rid for rid, (v, _, _) in mapping._fp_verdicts().items()
                         if v in mapping.REGRESSION_SENSITIVE_VERDICTS]
        self.assertTrue(still_watched, "this test has no example if no watch remains open")
        for rid in still_watched:
            self.assertEqual(mapping.classify_analyzer_divergence(rid)[0], "unreviewed",
                             f"{rid} appears closed while still under watch")

    def test_aggregation_verdict_implies_agg_rules_membership(self):
        """Bir kuralı AGREGAT diye yargılamak, onu `AGG_RULES`'a yazmayı GEREKTİRİR.

        🔴 Bu depoda ALTI kez atlandı: `STM_014`, `DQ_016`, `SHP_024`, `FIN_018`,
        `FIN_007`, `FIN_014`. Her seferinde kural dedup'u YAPIYORDU, hüküm de
        "agregasyon farkı" diyordu, ama `AGG_RULES` bilmediği için her koşum aynı
        oranı sahte `md_mapped_under` olarak raporladı. `DQ_016`'nın kendi yorumu
        bunu "kendi dersimizin tekrarı" diye yazar — yani hata, dersi yazdıktan
        SONRA da tekrarlandı.

        Dedup yazmak ile onu ilan etmek iki ayrı adımdır ve ikincisini hiçbir şey
        zorlamıyordu. Artık zorluyor.
        """
        import csv as _csv
        ledger = Path(__file__).resolve().parent / "fp_adjudication.tsv"
        with ledger.open(encoding="utf-8", newline="") as fh:
            agg_judged = {r["rule_id"].strip() for r in _csv.DictReader(fh, delimiter="\t")
                          if (r.get("verdict") or "").strip() == "AGGREGATION"}
        self.assertTrue(agg_judged, "no AGGREGATION verdict — the test has no example")
        missing = sorted(agg_judged - set(audit.AGG_RULES))
        self.assertFalse(missing,
                         f"rules judged AGGREGATION but absent from AGG_RULES: "
                         f"{', '.join(missing)}. A verdict is not enough; add them to the "
                         f"AGG_RULES set in `md_parity_audit.py`, or every run reports this rule "
                         f"as a false `md_mapped_under` result.")

    def test_fix_confirmed_requires_a_measurement(self):
        """`FIX_CONFIRMED` nöbeti KAPATIR, dolayısıyla ucuz yazılamamalıdır.

        Bir nöbeti "kanıtlandı" diye kapatmak, o kuralın satırlarını görünürden
        çıkarır. Ölçüm yapılmadan yazılırsa `FALSE_POSITIVE_FIXED`'i bastırmanın
        kestirme yolu olur ve kapı tam da yakalamak için var olduğu şeyi kaçırır.
        Bu yüzden her `FIX_CONFIRMED` satırı, hükmün ADINI VERDİĞİ feed'i (
        `sampled_from`) ve gerekçesinde o feed'in ölçülen geçişini taşımak zorundadır.
        """
        import csv as _csv
        ledger = Path(__file__).resolve().parent / "fp_adjudication.tsv"
        with ledger.open(encoding="utf-8", newline="") as fh:
            rows = [r for r in _csv.DictReader(fh, delimiter="\t")
                    if (r.get("verdict") or "").strip() == "FIX_CONFIRMED"]
        self.assertTrue(rows, "no FIX_CONFIRMED record — the test has no example")
        for r in rows:
            rid = r["rule_id"]
            self.assertTrue((r.get("sampled_from") or "").strip(),
                            f"{rid}: FIX_CONFIRMED does not name the measured feed")
            self.assertTrue((r.get("examples_read") or "").strip() not in ("", "0"),
                            f"{rid}: FIX_CONFIRMED was written without reading an example")
            reason = r.get("reasoning") or ""
            self.assertIn("->", reason,
                          f"{rid}: FIX_CONFIRMED rationale does not contain the measured transition")

    def test_not_adjudicated_never_overwrites_a_real_verdict(self):
        """`NOT_ADJUDICATED` bir hüküm DEĞİL, hüküm verilmediğinin kaydıdır.

        Genellikle bir kuralın YENİ bir alt vakası bulunduğunda düşülür. Daha eski
        bir gerçek hükmü ezmesi, verilmiş bir kararı geri almak olurdu. `AGN_003`
        tam bu durumda: 31934698855'te TRUE_POSITIVE, 31981225727'de çift-şema alt
        vakası için NOT_ADJUDICATED.
        """
        self.assertEqual(mapping._fp_verdicts()["AGN_003"][0], "TRUE_POSITIVE")
        self.assertEqual(mapping.classify_analyzer_divergence("AGN_003")[0],
                         "adjudicated:TRUE_POSITIVE")

    def test_every_adjudicated_rule_still_exists(self):
        """Kaldırılmış bir kural hakkındaki hüküm ölü ağırlıktır ve fark edilmez."""
        registry = (Path(__file__).resolve().parents[1]
                    / "crates" / "rules" / "src" / "registry.rs").read_text(encoding="utf-8")
        known = set(re.findall(r'r(?:_noscore)?!\("([A-Z]{2,4}_\d{3}[a-z]?)"', registry))
        for rule in mapping._fp_verdicts():
            with self.subTest(rule=rule):
                self.assertIn(rule, known, f"verdict exists for {rule}, but the rule is absent from the registry")

    def test_the_two_biggest_generic_codes_resolve_by_context(self):
        """#165: `foreign_key_violation` ve `duplicate_key` bağlamı STANDART DIŞI
        anahtarlarla taşır ve çıkarıcı onları görmüyordu.

        `_filename`/`_field` yalnız `filename`/`fieldName` okuduğu için bu iki kod
        "bağlamsız" görünüyordu; biri `_ctx` girişi yazsaydı bile ASLA eşleşmezdi.
        İkisi korpusta 9,3M notice taşıyor ve 36 kuralımız onlara düşüyordu.
        """
        cases = [
            ("foreign_key_violation", {"childFilename": "trips.txt", "childFieldName": "shape_id"}, "TRP_004"),
            ("foreign_key_violation", {"childFilename": "transfers.txt", "childFieldName": "to_stop_id"}, "TRF_003"),
            ("foreign_key_violation", {"childFilename": "fare_rules.txt", "childFieldName": "origin_id"}, "FRL_003"),
            ("duplicate_key", {"filename": "routes.txt", "fieldName1": "route_id"}, "RTS_001"),
            ("duplicate_key", {"filename": "translations.txt", "fieldName1": "table_name,field_name,language"}, "TRN_005"),
        ]
        for code, sample, expected in cases:
            with self.subTest(code=code, sample=sample):
                result = mapping.resolve_mapping(code, {"sampleNotices": [sample], "totalNotices": 1})
                self.assertIn(expected, result.analyzer_rules)
                self.assertEqual(result.kind, "context-dependent")
                self.assertEqual(result.unresolved_samples, 0)

    def test_context_extractor_reads_the_child_and_composite_key_shapes(self):
        """If the extractor silently returns empty, context looks absent and the code stays unmapped."""
        self.assertEqual(mapping._filename({"childFilename": "trips.txt"}), "trips.txt")
        self.assertEqual(mapping._field({"childFieldName": "shape_id"}), "shape_id")
        # duplicate_key gives ALL columns of a composite key as one string.
        self.assertEqual(mapping._field({"fieldName1": "table_name,field_name,language"}), "table_name")
        # Standard keys retain priority.
        self.assertEqual(mapping._field({"fieldName": "stop_id", "childFieldName": "trip_id"}), "stop_id")

    def test_no_md_equivalent_entries_name_real_rules_and_are_not_also_mapped(self):
        """#165'in çıktısı: MD'de karşılığı ARANIP bulunamamış kontroller.

        İki şey doğrulanır — kural gerçekten var, ve aynı kural bir yandan
        eşlenmiş de değil. İkisi birlikte olsaydı liste "aradık, yok" demek
        yerine kendi eşlememizi yalanlıyor olurdu.
        """
        registry = (Path(__file__).resolve().parents[1]
                    / "crates" / "rules" / "src" / "registry.rs").read_text(encoding="utf-8")
        known = set(re.findall(r'r(?:_noscore)?!\("([A-Z]{2,4}_\d{3}[a-z]?)"', registry))
        mapped = {r for rules in audit.MAP.values() for r in rules}
        mapped |= {r for e in mapping.CONTEXT_MAPPINGS for r in e.analyzer_rules}
        for rule, reason in mapping.NO_MD_EQUIVALENT.items():
            with self.subTest(rule=rule):
                self.assertIn(rule, known, f"{rule}: no such rule in the registry")
                self.assertNotIn(rule, mapped, f"{rule}: both absent from MD and mapped")
                self.assertGreater(len(reason), 60, f"{rule}: rationale is too short")

    def test_every_mapped_rule_exists_in_the_registry(self):
        """Var olmayan bir kurala eşlenen kod SESSİZ bir MISS üretir.

        Eşleme "bu MD kodunun bizdeki karşılığı X" der; X yoksa benchmark sonsuza
        kadar "MD raporladı, biz susuyoruz" yazar ve hiçbir şey itiraz etmez.
        """
        registry = (Path(__file__).resolve().parents[1]
                    / "crates" / "rules" / "src" / "registry.rs").read_text(encoding="utf-8")
        known = set(re.findall(r'r(?:_noscore)?!\("([A-Z]{2,4}_\d{3}[a-z]?)"', registry))
        self.assertGreater(len(known), 500, "registry parsing returned empty — investigate the query first")
        for code, rules in audit.MAP.items():
            for rule in rules:
                with self.subTest(code=code, rule=rule):
                    self.assertIn(rule, known, f"{code} → {rule}: no such rule in the registry")
        for entry in mapping.CONTEXT_MAPPINGS:
            for rule in entry.analyzer_rules:
                with self.subTest(code=entry.md_code, rule=rule):
                    self.assertIn(rule, known, f"{entry.md_code} → {rule}: absent from the registry")


if __name__ == "__main__":
    unittest.main()
