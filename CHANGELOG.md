# Changelog

All notable changes to this project are documented here.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

## [0.27.0] - 2026-12-31

Highlights. **Read this first if a publication gate or a script uses the results:**

- **Some feeds that were publishable no longer are.** Three Spec rules are now Critical, and a Critical Spec finding blocks publication: `SHP_028` (`shape_dist_traveled` repeats at another place), `ARC_024` (the whole feed sits in a folder of the ZIP) and `STM_060` (on-demand zones and windows of a trip overlap). In the MobilityData catalogue 865 of 4,565 feeds are now not publishable; 106 of them are newly blocked by these rules (`SHP_028` 87, `ARC_024` 19, `STM_060` 1).
- **Some feeds are publishable again:** those blocked only by a stray `.txt` file in a folder, by translations of an unofficial file or column (`TRN_001`, `TRN_002`), or by a valid polygon whose rings meet at one point (`LOC_011`).
- **`TRP_026` is gone (675 rules).** Read `OPR_011`, which reports the same calendars, one finding per calendar.
- **Fewer, grouped findings.** When one cause concerns nearly the whole feed, these rules give one finding instead of a list: `ARC_024`, `CAL_011`, `CLD_006`, `CLD_007`, `DQ_003`, `DQ_004`, `GEO_006`, `RTS_022`, `RTS_030`, `SHP_012`, `SHP_028`, `SHP_030`, `STM_029`, `TRP_022`. The full list of records is not in the JSON for such feeds.
- **Exit code 2 instead of 1 for a large damaged file in the ZIP.** Damage in `stop_times.txt`, `trips.txt`, `shapes.txt` or `calendar_dates.txt` over 16 MB now stops validation with `ZipUnreadable`; before, the damaged rows were validated.
- **`--fail-on` looks at all findings,** also at those `--max-notices-per-rule` leaves out, so a run that passed can now fail.

**Security and speed:** small constructed feeds could keep the validator busy for minutes or use gigabytes of memory; the known cases are closed. **Fewer false alarms,** among them `GEO_002`, `STP_029`, `STM_014`, `STM_028`, `FRL_007`, `VAT_001`, `CAL_010` and `OPR_012`. **A file that cannot be read in full** no longer makes its records look missing; the result says that it is incomplete.

### Added

- **`partial.incomplete_files` lists files that were read only in part** (JSON and SDK), so tools need not parse the message in `root_structural_errors`. Absent when there are none.

### Changed
- **`STP_029` allows 300 m between a stop and its station (was 150 m).** Between 150 and 300 m most findings were ordinary: large junctions, metro entrances, stops named like their station. On 1,661 local feeds 1,861 findings become 329. Set `stop_far_from_parent_m` to keep the old limit. The settings page showed 100 m as the default; it now shows the engine's value.
- **`GEO_002` reports a stop that no trip uses only beyond 1,500 km.** The timetable cannot confirm such a stop, and most of them were real places. A stop whose station has trips keeps the normal limit, and so does every stop when `stop_times.txt` has no usable rows.
- **`DQ_021` counts dates in `calendar_dates.txt`.** The summary called the number of services "primary key duplicates"; it now gives the repeated dates and the services, and French and Japanese also name the dates that are both added and removed. `observed_value` is still the number of services; `details.repeated_dates` is new.
- **`CAL_011` and `RTS_030` give one finding for the feed when they concern many calendars or routes.** More than 100 calendars without a trip, or more than five routes with an extended `route_type`, were listed one by one (219,514 calendars in one feed). The summary has the counts, an example or the most common types, and `instance_count`, so scores do not change. JSON readers no longer get every calendar or route of these feeds.
- **`ARC_024` is one critical finding when the whole feed sits in a folder of the ZIP.** The specification requires the files at the root, and consumers that look there find nothing. It was one medium finding per file, with a publication score of 100 next to "not publishable". The feed is still read in full, so its coverage now counts as complete and the report names the folder instead of an unreadable file. JSON readers get the number of files and the folder in `details`; the status stays `partial`.
- **`SHP_012` is one finding when the shapes are in the wrong part of the world.** Where at least 90% of the shapes that trips use (and more than 5) lie over 100 km from every stop, one finding for the feed says that the coordinates of `shapes.txt` look wrongly converted. The `GEO_009` and `SHP_014` findings on these shapes are dropped. JSON output has no per-shape or per-stop list for such feeds; scores do not change.
- **`RTS_022` is one finding when nearly every long name repeats the short name.** Where that holds for at least 90% of the routes (and more than 5), one finding for the feed gives the counts and an example instead of one per route. JSON readers get the number of routes, not the list, in such feeds. Scores do not change.
- **`SHP_030` is one finding when the shapes have no distances at all.** Where at least 90% of the shapes have no `shape_dist_traveled` (and more than 5 are reported), one finding for the feed gives the counts and an example instead of one per shape. JSON readers get the number of shapes, not the list, in such feeds. Scores do not change.
- **`STM_029` is one finding when nearly every trip is too short.** Where at least 90% of the trips (and more than 5) take less than the minimum, one finding for the feed gives the counts and an example; the arrival at the last stop is usually a copy of the first departure. JSON output no longer lists each of those trips. Other feeds keep one finding per trip, and scores do not change.
- **`TRP_022` is one finding when agencies use the same `block_id` values.** Merged feeds often repeat the vehicle numbers of their sources; the advice is now to make the numbers unique, not to move the trips. JSON output has one record with the counts and an example instead of one per trip. Overlaps inside one agency are still listed one by one, and scores do not change.
- **`DQ_003` and `DQ_004` are one finding when nearly every route lacks the field.** Where at least 90% of the routes (and more than 5) have no `route_desc` or `route_url`, one finding for the feed replaces one per route. It gives the counts and the first five routes (`details.affected_routes`, `total_routes`, `example_routes`), not the full list. Scores do not change.
- **`SHP_028` is critical and blocks publication.** `shape_dist_traveled` must increase from point to point; a value that repeats at another place breaks the same provision as a falling one (`SHP_005`). In the corpus 87 of 4,565 feeds are newly not publishable because of it. Where one cause explains at least 90% of the findings (and more than 5), one finding for the feed gives the counts and an example instead of one per shape: distances rounded too coarsely (kilometres with two decimals give points closer than 10 m the same value), or a column with the same value at every point. JSON readers get the number of shapes, not the list, in such feeds. Shapes the cause does not explain keep their own finding.
- **`STM_060` is critical and blocks publication.** Two on-demand records of a trip whose zones, windows and services overlap at once are forbidden by the specification.

### Removed
- **`TRP_026` is gone; `OPR_011` reports the same calendars (675 rules).** Both said that a calendar used by trips has no active day, on exactly the same condition. `OPR_011` keeps its high severity and gives the trip and route counts with an example trip. Scores do not change: `TRP_026` already had no weight next to `OPR_011`. Tools that look for `TRP_026` in the JSON output should read `OPR_011`, which has one finding per calendar.

### Fixed
- **The web app says why a feed could not be read.** A damaged ZIP gave only "Could not read the GTFS ZIP archive." in English; the page now shows the engine's message with the file name and what to do.
- **`STM_060` needs zones that share area.** Neighbouring zones with a common border were reported as overlapping, and a zone that fills a hole of another one would have been. Two zones with the same outline are now found.
- **`OPR_011` no longer reports a blank `service_id` as a calendar named ''.** `TRP_035` already reports the missing value, and `ARC_025` the missing column. The Analytics score of such feeds rises slightly.
- **A stray `.txt` file in a folder no longer blocks a complete feed.** With all required files at the root, an extra `old/stops.txt` made the result `partial` and not publishable. It is still reported by `ARC_024`, as medium, and the advice is now to move the file only if the feed needs it and to delete it otherwise.
- **Planner cards of feed summaries no longer point to a list that does not exist.** They showed the count as a record and said that the rest was in the technical report. An example record is shown as an example, `GEO_006` counts its long stretches, `SHP_028` shows the whole shape, and routes whose colour is white are drawn grey on the map.
- **`SHP_024` leaves shapes in another unit to `STM_024`.** With kilometres in `stop_times.txt` and metres in `shapes.txt` every stop was listed as off its place, next to the one finding that names the cause. Shapes whose distances differ without a unit to explain it are still listed.
- **`STM_024` also judges trips where two neighbouring stops share a distance.** Rounded distances made it skip the trip, so it counted too few shapes and trips.
- **`SHP_024` measures to the nearest of the points that share a distance.** Where several shape points carry the stop's `shape_dist_traveled`, it used the last of them, so stops on the line of a shape with 0 throughout were "119 km away". `SHP_028` reports such shapes. Stops off that stretch are still reported.
- **`STM_028` accepts 12 to 16 hours between two stops when the way takes that long.** International coaches such as Berlin–Lviv were reported as too long. The leg itself must run at 25–100 km/h; a longer or slower gap is still reported.
- **`STP_029` skips a stop or station at 0,0.** `GEO_016` already reports it; one station at 0,0 was repeated for each of its stops.
- **`GEO_009` and `SHP_024` skip a stop at 0,0.** `GEO_016` already reports it; its distance to the shape repeated the same fault twice. Stops at any other wrong place are still reported.
- **Speed checks no longer measure to a stop at 0,0.** `GEO_016` reports such a stop; `STM_012`, `STM_014`, `STM_026`, `STM_061` and `OPR_008` repeated the fault as impossible legs of thousands of kilometres and advised checking the times. Stops at any other wrong place are still measured. `STM_025` no longer looks at the time to or from such a stop either.
- **`STM_029` accepts real short hops.** Stops a few hundred metres apart are often given the same minute, which read as a trip of 0 seconds. Such a trip is no longer reported when its way along the stops fits the time at 50 km/h, allowing for times rounded to the minute.
- **`TRP_022` accepts one ferry sailing listed as several trips.** A ship that calls at several docks is often written as one trip per pair of docks. Such trips are no longer reported when one ship can make them all: one arrival and one departure at each dock, at a possible speed.
- **`TRP_022` no longer reports a trip as overlapping its own copy.** A trip written twice in one vehicle block is already reported by `TRP_036`, once for the feed. Overlaps between different trips stay.
- **`CAL_010` and `OPR_012` look at the whole route, not at one calendar.** Many feeds have a calendar of its own for each day, holiday or season. A short calendar is accepted when every route it serves runs on enough days with all its calendars; a gap is accepted when every route runs on the same weekdays with another calendar. `CAL_010` also skips calendars that no trip uses, which `CAL_011` reports.
- **The browser no longer runs out of memory on a large, damaged ZIP.** The first pass over `stop_times.txt` and `shapes.txt` already saw the damage but said nothing, and the damaged rows were then read. Validation now ends there with "the ZIP file is damaged".
- **`STM_028` no longer reports real long-distance trips.** A trip that averages at least 25 km/h with at most 12 hours between stops, or a ferry at 20 km/h or more, is accepted however long it takes. Trips made long by a wrong time are still reported.
- **Missing wheelchair information is one finding per feed.** Above 80% of trips, `TRP_028` repeated what `TRP_025` says; now only `TRP_025` is reported there.
- **`FRL_008` respects fare rules without a route.** Such a rule applies to every route, so no route is reported as having no fare rule beside one.
- **`STP_033` asks for `zone_id` only where a fare rule uses zones.** Feeds with route fares alone got "fare calculations may be affected".
- **A misspelt pickup window column is named.** When `stop_times.txt` has `start_pickup_dropoff_window` instead of `start_pickup_drop_off_window`, `STM_015` and `STM_016` now say so instead of only asking for an arrival time (`details.message_variant = misspelt_window`).
- **`GEO_022` stops at 90 degrees.** A latitude beyond 90 is not close to a pole but invalid; `STP_003` already reports it.
- **Clearer texts:** `PTH_012` counts "stops or platforms", since fare gates and halls are often written with `location_type=0`; `GEO_019` mentions decimal commas.
- **`FRL_009` no longer asks for a fare between two platforms of one stop.** Where every platform is a fare zone of its own, a loop connects both sides of a stop; zones with the same stop name within 300 m are now one place.
- **`STM_008` reports times that go back shortly after midnight.** A step such as `00:10:10` → `00:09:31` was taken for another midnight and 24 hours were added, which hid the error. Only a step back of 6 hours or more is a midnight now.
- **Shapes that only join the stops with straight lines are one `GEO_006` finding.** More than 50 long stretches from a stop straight to the next one share one cause, missing road points, and were thousands of `GEO_006`/`GEO_007` findings. The summary counts the stretches and shapes and shows the longest; other jumps are still reported one by one.
- **`GEO_006` and `GEO_007` accept straight lines of ferries and aircraft.** A run no longer than the farthest two consecutive stops of the shape's trips is normal there. A longer one still means that a point is out of place.
- **`FRL_007` accepts a flat fare.** When `fare_rules.txt` holds only one fare without conditions, that fare applies to every journey and nothing is unclear. The finding stays where several such fares, or a rule with a condition, stand beside it. 64 of 67 checked feeds lose it.
- **`FRL_009` no longer asks for a fare from a stop back to itself** on loop trips. Pairs inside one zone still need a fare when the trip serves two stops there. 36 checked feeds have fewer missing pairs, 9 of them none.
- **`GEO_002` no longer reports far stops that the timetable reaches.** A stop far from the middle of the network counts as in place when a trip can get to it from its neighbouring stops at the speed of the route type and the stops link back to the network. Night coaches, ferries and cross-border trains were reported as coordinate errors. Stops no trip serves are still reported. The station of a stop in place, and its other stops close by, count as in place too. In 32 checked feeds with the finding, 204 of 307 findings disappear.
- **`STM_028` no longer reports durations made up of days added by mistake.** When times after midnight went back a little, or a trip repeated its `stop_sequence`, 24 hours were added each time: a half-hour trip read as 456 hours. Trips whose own times exceed the limit are still reported.
- **`BKR_006` accepts `prior_notice_duration_min` = 0.** GTFS defines the field as a plain integer. Negative and non-numeric values are still reported.
- **A large, damaged `stop_times.txt` in the ZIP now stops validation with a clear message**, as other files already did: `ZipUnreadable`, exit code 2 instead of 1. Before, one damaged byte could produce millions of findings about rows that were never written. This concerned files over 16 MB; the same holds for `trips.txt`, `shapes.txt` and `calendar_dates.txt`. The message now says that the ZIP is damaged and asks to create or download it again.
- **`STM_024` says "different units" only when the ratio fits a unit difference.** Otherwise it says that the stop and shape distances do not match. Counts and severity are unchanged.
- **`TRN_002` is Info when the file has the translated column.** GTFS allows translating columns outside the specification; two feeds were unpublishable only for this. A column the file does not have stays Critical.
- **`STM_014` and `OPR_008`: where a line passes a stop more than once, only a way forward along it counts.** Distance back along the line, stops over 100 m from it, and stops side by side on a loop could read as impossible speeds; the straight line is used there. The same holds when the way is over three times the feed's own distance for the leg: a line drawn back and forth over one road (mdb-1900, 1088 m for 292 m).
- **`TFR_005` treats a timeframe with empty start and end as the whole day**, as GTFS defines it, so its overlaps are reported. A range inside a longer earlier one is now also found when another range lies between them.
- **`PTH_012` counts every platform of a station that has pathways but no entrance.** Platforms outside the pathway graph were left out there, although GTFS requires each platform to be connected; `stop_access=1` stays exempt. Of 925 checked feeds one changed, from 1,772 to 2,404 platforms.
- **`STM_050` no longer counts rows without a time.** GTFS asks for `timepoint` only where an arrival or departure time is given. The finding disappears where only such rows were empty.
- **`TRN_001` no longer blocks publication for translations of an unofficial file.** GTFS advises against translating tables it does not list but allows translating unofficial fields, so this is not a clear violation. When `table_name` names a file that is in the archive but not in GTFS (such as `pattern_jp`), the finding is now Info; a name with no file behind it, or with `.txt` in it, stays Critical. Two of the checked feeds were unpublishable only because of this.
- **`STM_048` and `STM_049` no longer advise an impossible time.** `18:49` followed by `09:04` got "use 33:04:00". When the gap would be over 4 hours even past midnight, no corrected time is named and the finding asks to check the times. Counts and severity do not change. The Japanese and French texts no longer print the time as a number of trips.
- **`STM_047` no longer asks for times where GTFS forbids them.** On rows with a pickup/drop-off window it now asks to set `timepoint` to 0 or leave it empty. Counts and severity do not change.
- **Clearer texts:** impossible dates are described in English instead of Turkish in the English output, `CAL_005` prints dates with their leading zeros, `TRN_003` says when `language` is empty, and `ARC_012` no longer calls every missing trailing column optional.
- **CLI: the summary says when the scores come from an incomplete validation.** A feed with an unreadable required file showed `pub_score: 100.0` without a word. A `score_note` line now says that such scores are not comparable; the scores and the JSON do not change.
- **An unreadable file no longer makes its records look missing.** One byte that is not UTF-8 in `stops.txt` gave the correct `ARC_002` and then 492 Critical `TRN_004` findings about stops that are in the file. ID lookups and "file is missing" rules (among them `TRN_004`, `RTS_002`, `FRL_001`, `FRL_002`, `FAR_008`, `TRP_003`, `CLD_004`, `OPR_011`, `JPN_001`, `JPN_004`, `JPN_007`, `XFL_014`, `XFL_016`) are now skipped for such a file and named in `partial.skipped_checks`. Rules that look into several files (`TRN_004`, `JPN_019`, `XFL_014`, `XFL_015`, `NTC_006`) stay silent only about the unreadable one. The feed is still PARTIAL and not publishable. Files that are absent are judged as before.
- **Railways are no longer measured with bus limits when `routes.txt` is unreadable.** Without route types, `GEO_006`, `GEO_007`, `GEO_009`, `SHP_012`, `SHP_014`, `SHP_024` and `STM_045` now use the wider railway limits; `STM_017` and `OPR_015` are skipped. In 80 local feeds with rail or ferry lines this had made up to 2,984 false findings per rule.
- **Feeds built from very long trips, calendars or shapes, or from thousands of stops in one place, no longer take minutes.** `STM_061`, `VAT_003`, `STP_016`, `STP_017`, `STP_046`, `STP_047`, `SHP_016` and the calendar rules compared every pair or walked every day; they now go to the candidates directly. The findings do not change. In a trip of more than 2,000 calls, `STM_061` stops searching from a stop at the first one more than 100 km away.
- **`STM_061` no longer misses a too fast pair of distant stops in a trip whose times run backwards.** The search ended at a late arrival although a later stop had an earlier one.
- **Long service calendars and large vehicle blocks no longer use gigabytes of memory.** Service days are kept as date ranges instead of one entry per day, and `TRP_022` looks for the one overlap per trip that is reported instead of building every pair. The findings do not change.
- **`SHP_017` no longer takes minutes on a shape that passes its stops thousands of times.** A constructed 6 MB feed did not finish in 9 minutes. The findings do not change.
- **`STM_014` measures out-and-back lines within one drive.** When the shape passes a stop more than once, the two stops of a segment could be matched to different passes, and 390 m was measured as 1137 m (136 km/h instead of 47). `OPR_008` uses the same distance.
- **`VAT_005` counts all isolated stops.** The count stopped at 200, the length of the stop list. The full count is also in `details.isolated_stop_count`.
- **`VAT_003` says what it compares with:** the trips of the same path departing closest in time, which can be hours away, not "this hour". The findings do not change.
- **`ATR_001` no longer says that records without `attribution_id` cannot be told apart.** They cannot be referred to by ID. The findings do not change.
- **`CAL_023` counts full years from today.** It compared only the year numbers, so on 2026-12-25 an end date of 2029-09-05 was "3 years or more" away. The expected value is now today's date plus the limit.
- **`STM_014` no longer guesses where a stop that a trip serves twice lies on the shape.** The place of the other call could be taken, and 304 m in 31 seconds was reported as 137 km/h. Such segments use the straight line unless `shape_dist_traveled` gives the place. `OPR_008` uses the same distance.
- **`GEO_009` prints the distance to the shape.** For a stop outside the box around the shape it printed the distance to that box, which is shorter. The number of findings does not change.
- **`STM_017` no longer says that stop positions cannot be checked.** Without `shape_dist_traveled` they can still be estimated from coordinates. Counts and scores do not change.
- **`DQ_005c` no longer calls a coordinate with a stray space missing.** A feed that writes `"  45.5"` got "coordinates are missing on 100% of stops" although every stop had one. `DQ_016` still reports the whitespace. Scores of such feeds can rise.
- **`VAT_001` reports two routes only with identical trips or the same name.** Sharing 85% of the stops was enough to be called a probable duplicate, also for the two directions of a line and for lines with their own timetable. Now the routes must also have trips with the same stops and times on a common day (`details.identical_trips`), or the same short or long name; the second case has its own message, that one route may be split over several `route_id`s (`details.message_variant: same_name`). 809 local feeds: 1,240 → 432 findings, 162 → 77 feeds.
- **`STM_017` names the file it looks at.** The feed summary said that `shape_dist_traveled` is not used anywhere in the feed, also when `shapes.txt` has it; it now says that `stop_times.txt` has no values. Counts and scores do not change.
- **`GEO_013` (Info) counts stops whose coordinates have a stray space too,** and no longer a stop that has only a latitude. It was missing when every coordinate of the feed was padded.
- **HTML report: the line with the feed name starts with "Source:" again,** not with the name of a missing translation.
- **Website: every page, report and export now says when a feed was read only in part.** The executive report counted "0 publication blockers", the planner page and the HTML report gave a normal verdict, the file list and the file map could call the damaged file clean, and the comparison showed its scores without a word. Golden JSON gets `validation.coverage_complete: false` for such runs; other snapshots are unchanged.
- **Website: the score summary on the start page now says when a feed was read only in part.** It showed the scores without a word, up to a green 100, and only the report page explained that the validation was incomplete.
- **CLI: a `stop_times.txt` without a `trip_id` column is no longer called empty.** The parallel reader read none of its rows, so `ARC_035` ("no data rows") and `DQ_009` came on top of the missing column (`ARC_011`), and the score was lower than on the website and in the SDK.
- **A blank line after the UTF-8 byte order mark is no longer taken for the header row** in `trips.txt`, `shapes.txt` and `calendar_dates.txt`, and in `stop_times.txt` in the SDK and on the website. The real header was read as data (`ARC_034`).
- **CLI: a `stop_times.txt` that breaks off keeps the rows before the damage,** as on the website and in the SDK. The parallel reader dropped the whole file, so defects in the readable part went unreported. The run is still PARTIAL and not publishable.
- **`TRP_022` gives the same result in every run when a `trip_id` is repeated,** and no longer reports a trip as overlapping itself.
- **`LOC_011` accepts polygons whose rings all meet at one point.** The shared point was counted once per pair of rings and looked like a closed loop, so a valid polygon got a Critical finding that blocks publication. The rule also finds two cases it missed: a line that goes out and back when its tip is written twice, and a ring with fewer than three different points. 80,000 generated polygons now give the same answer as the JTS library; no local feed is affected.
- **A root cause that hides a publication blocker is labelled as a blocker in R9.** An invalid `location_type` (`STP_008`, High) explains `STP_012` (Critical), so R9 lists only the first; the feed was not publishable and no R9 item said why. Scores do not change.
- **A rule whose findings have different severities counts with the worst one.** `STM_028` is Info on rail and High otherwise; the score and the R9 priority took whichever trip came first. No local feed changes its score.
- **CLI: `--fail-on` looks at all findings, not only at those left by `--max-notices-per-rule`.**
- **CLI: filters keep the number of affected rows in R9.** With `--rule`, `--severity` or `--class`, `affected_instance_count` fell to the number of findings, although one finding can stand for many rows.
- **CLI: `--rule` with an unknown rule ID now prints a warning on stderr.** Output and exit code stay as they were.
- **SDK types: `NameIndex` now declares `route_colors`, `service_days`, `route_long_names` and `stop_codes`,** which the engine already returned.
- **Docs: with `--fail-on*` a `PARTIAL` run still exits with 1.** The English, Japanese and French guides said otherwise. The SDK README now gives the real input limit of the wasm64 engine, 4 GiB.
- **`CLD_006` and `CLD_007` now report every service, not only one per feed.** Findings without a line number shared one identity in the duplicate filter, so one service with too many calendar exceptions hid all the others. `XFL_031` (ID clash with a location group) had the same defect. Counts of these rules go up; feeds that have them get more findings, not new problems. When more than 100 services of a feed are concerned, each rule gives one summary instead: the number of services, the one with the most exceptions and five examples.
- **`ARC_020` no longer recommends `shapes.txt` when `stop_times.txt` was read only in part.** An unread trip with continuous pickup would make the file required instead; the check is named in `partial.skipped_checks`.
- **A file read only in part no longer supports claims about what is missing from it.** When `stop_times.txt`, `trips.txt`, `shapes.txt` or `calendar_dates.txt` broke off after some rows, the unread rows made IDs look undefined or unused: one feed cut in `trips.txt` got thousands of Critical `STM_001`. 76 rules that need the whole file, such as `STM_001`, `TRP_004`, `TRP_003`, `SHP_018` and the headway comparisons, are now left out for the file that broke off and named in `partial.skipped_checks`. Rules about one trip or shape still judge the ones that were read in full; the trip or shape in which reading broke off is left out. The run stays PARTIAL and not publishable.
- **The row in which reading failed is no longer checked.** A file that broke off in the middle of a row had that half row reported as a wrong column count, a bad time or even as invalid UTF-8.
- **An unreadable `stop_times.txt` no longer looks like trips without times.** When the file failed before giving a single row, `XFL_002`, `XFL_012`, `STP_020`, `DQ_005b` and `DQ_009` reported every trip, route and stop as unused. They are now skipped and, with `TRP_036`, named in `partial.skipped_checks`. `XFL_002`, `XFL_012` and `STP_020` are also skipped when the file was read only in part: a trip or stop that looks unused may be in the unread rows. The run stays PARTIAL and not publishable; its overall score can rise because the false findings are gone.
- **Browser: a large file that could not be read to its end now makes the result PARTIAL.** The path that keeps a feed loaded for new settings (used by the website) did not pass this on, so damage after the first 16 MB of a streamed file could come out as a complete, publishable result. The same path now also reports invalid UTF-8 found there. The CLI was not affected.
- **Rust API: a row budget is applied the same way in the parallel build.** `validate_with_stream_limit` read one row of `stop_times.txt` more than the budget, and with a budget of zero a filled `trips.txt` got `ARC_035` ("no data rows"). The CLI, the SDK and the site set no row budget and are not affected.
- **`STM_021` finds two stops at one coordinate whatever their times are.** The pair was missed when a row had no time, when both rows had the same time or when the times ran backwards. The rule stays Info and does not change scores; 10 of 1,398 local feeds get new findings, one of them 163 stop pairs.
- **CAL_008 now names the calendar that ends first.** With several end dates inside the warning period it showed the one written first in `calendar.txt`, even when another calendar ended earlier, and did not mention the rest. The finding now carries the later dates as `later_services`, `later_end_dates` and `last_end_date`.
- **TRP_003 is no longer hidden by another row with the same trip_id.** When one row's `service_id` only had a stray space, the undefined calendar on the other row was taken for the same whitespace problem and not reported.
- **A file that cannot be read to the end is no longer called empty.** When the data of `stop_times.txt`, `trips.txt` or `shapes.txt` is damaged before the first row, ARC_035 / ARC_009 said that the file has no data rows. The run is still PARTIAL and names the file that could not be read.
- **A last line with a single value and no line ending is no longer skipped** in `trips.txt`, `stop_times.txt`, `shapes.txt` and `calendar_dates.txt`. A file cut off in the first column of its last row looked complete; the row is now checked like in every other file. No local feed (1,458) ends this way.
- **`ARC_033` no longer reports a quoted header that follows a UTF-8 byte order mark.** In `trips.txt`, `stop_times.txt`, `shapes.txt` and `calendar_dates.txt` the mark made the first header cell look unquoted, so a valid file got a "quote in an unquoted field" finding (High) on line 2. Six of 1,458 local feeds.
- **A small ZIP with very many copies of one file name no longer keeps the validator busy.** The limits on comparing same-named files applied to each copy, so 1,024 records pointing at the same 1 MB file (a 59 KB archive) took 0.74 s to open, growing with every record. They now also cover the whole archive; past them the copies are not called identical (`ARC_038` instead of `ARC_039`), as already happened for a single oversized copy.

## [0.26.0] - 2026-12-23

Highlights. **Read this first if a publication gate or a script uses the results:**

- **Some feeds that were publishable no longer are.** 27 Spec rules are now Critical, and a Critical Spec finding blocks publication: `AGN_005`, `BKR_010`, `BKR_023`, `BKR_025`, `FIN_005`, `FIN_006`, `FRQ_011`, `FTR_009`, `FTR_011`, `LOC_001`, `LOC_011`, `PTH_012`, `PTH_016`, `STM_032`, `STM_048`, `STM_049`, `STP_010`, `TFR_003`, `TFR_005`, `TRF_004`, `TRF_017`, `TRN_003`, `TRN_004`, `TRN_015`, `TRN_017`, `TRP_004`, `TRP_019`. They are missing or invalid required values, dangling references, or rules the spec states with "must". In the MobilityData catalogue 762 of 4,565 feeds are now not publishable.
- **Fewer, grouped findings.** `STM_003` and `STM_004` come once per trip and `TRP_026` once per calendar, so finding counts drop; `details.instance_count` gives the number of rows or trips behind a grouped finding.

**No longer blocked by mistake:** feeds with rider notices (`notices.txt`), and feeds whose IDs differ only in surrounding whitespace. **18 new rules (676):** `NTC_001` to `NTC_012` for the rider notices GTFS adopted on 2026-12-17, `TRP_037` to `TRP_039`, `AGN_021`, `FRL_010` and `FPD_008`. **ZIP reading** moves to our own dependency-free `gtfszip` crate. **`line`** is now the line an editor shows.

### Fixed
- **A `locations.geojson` that begins with a UTF-8 byte order mark is now read.** It was reported as "not a valid GeoJSON document" (`LOC_012`) and every Flex zone check was skipped. Two corpus feeds; on one of them `STM_060` now reports 12 trips with overlapping zones.
- **`LOC_011` no longer reports a valid polygon whose hole touches the outer ring or another hole at one point.** The contact point could be counted as outside the outer ring or inside the other hole, depending on the edge it was on; the rule is Critical, so this blocked publication. Two corpus feeds.
- **`TRP_004` no longer reports two kinds of `shape_id` that are not missing shapes.** A value made only of NUL characters counts as empty, and a shape whose id has surrounding whitespace in `shapes.txt` is reported by `DQ_016` alone. Three corpus feeds; on two of them this Critical finding was the only one blocking publication.
- **A reference broken only by whitespace around an ID is no longer reported as a missing record.** With `"R1 "` in `routes.txt`, every `R1` in another file was a Critical finding (`TRP_002`, `FRL_002`, `TRF_008`…) unless that file had padding of its own, and fields such as `parent_station` and `from_route_id` were never recognised. All reference rules now share one table; such findings are counted under the `DQ_016` finding of the file that carries the whitespace. The same holds when whitespace before an opening quote (`, "CMO"`) makes the quotes part of the ID. An ID missing even after trimming is still reported. `DQ_016` now also covers the feature `id` values of `locations.geojson`, so a `location_id` broken only by whitespace there is declared the same way; in a feed without `stops.txt` it no longer causes a false "missing `stops.txt`" error (`ARC_004`). Three corpus feeds; on two of them these findings alone blocked publication.
- **Long lists of padded IDs in `XFL_015` and `XFL_014` are declared under `DQ_016`.** The check read the finding's list, which is cut at 4096 characters, so a feed with about a hundred or more padded `attributions.txt` references was blocked from publication.
- **Whitespace around a route ID no longer makes a transfer contradict its trip.** `XFL_020` and `TRF_017` blocked publication although both files name the same route; `DQ_016` reports the whitespace.
- **Fare zones written with whitespace and quotes (`, "Z1"`) are recognised.** `FRL_003`, `FRL_004` and `FRL_005` blocked publication for zones that stops.txt defines; `DQ_016` reports the whitespace.
- **Whitespace around an ID no longer makes platforms unreachable or trips empty.** `PTH_012`, `PTH_013`, `DQ_005b` and `XFL_021` are declared under `DQ_016` when they disappear once IDs are compared without the whitespace. `DQ_005b` claimed "no trip has stop times" for five corpus feeds whose trips match once the whitespace is ignored.
- **`TRP_004` reports a padded `shape_id` that `shapes.txt` does not define in any form.** Such a trip counted its own `shape_id` as the definition, so the finding was hidden as a whitespace problem.
- **`STM_021` reports two stops at one coordinate again when `shape_dist_traveled` differs between them.** Since the speed rules use the feed's own distances, such a pair no longer counted as zero distance.
- **`STM_035` skips two rows with the same `stop_sequence`.** They are one row written twice, which `STM_032` reports (Critical). On a feed with 1.16 million such rows, memory had grown from 0.8 to 3.5 GB.
- **A feed with rider notices is no longer blocked from publication.** GTFS adopted `notices.txt`, `notice_assignments.txt` and `trip_segments.txt` on 2026-12-17 (MobilityData/gtfs pull request 638). A `translations.txt` row with `table_name=notices` got `TRN_001` (Critical), and each of the three files got `ARC_007` with advice to remove it. The files and their columns are now known: `ARC_025` reports a missing required column, `ARC_017` an unknown one, and `TRN_004` a translated `notice_id` that is not in `notices.txt`. The values inside the three files are checked by the new `NTC` rules below.
- **`PTH_012` no longer reports a stop marked `stop_access=1`.** The spec's "No locked platforms" requirement exempts such a stop ("assumed to be directly accessible from the street network"); the rule ignored it, so every one was reported. With `PTH_012` now Critical this wrongly blocked publication: in the corpus run 41 feeds checked, all findings of tdg-67595 (276), tdg-80921 and tdg-84182 (4) were such stops.
- `DQ_021` summary for `calendar_dates.txt` now says how many dates are written as both added (`exception_type` 1) and removed (2) for the same service, and carries `details.conflicting_dates`. The per-service findings had this note, but the file summary dropped it, so a real conflict looked like a harmless repeated row. Severity is unchanged (High).
- `DQ_021` remediation in English, French and Japanese said "Use unique stop_id values in stops.txt" for every file; it is now a general instruction for the affected file.
- `FIN_012` message is now English in the engine and CLI (`feed_start_date (…) is after feed_end_date (…).`); it had been written in Turkish, so every language showed Turkish. The Turkish translation comes from the locale.
- `FIN_020` no longer fires on an inverted feed window (end before start). It reported it as "only 0 days"; that case is `FIN_012`'s finding.
- `STM_035` (same stop twice in a row) no longer needs travel times or coordinates. A repeat whose two rows share one time, rows without times and stops without coordinates were skipped before; feeds with such repeats now get more `STM_035` findings. Severity and score weight are unchanged (Info, no score).
- **`AGN_011` no longer drops the `routes.txt` finding when `fare_attributes.txt` also lacks `agency_id`.** With several agencies, the rule reports each of the two files, but its findings were deduplicated once per feed, so only one survived. It is now one finding per file; such feeds get two `AGN_011` findings (Critical), as MobilityData reports both.
- **A whitespace-only `booking_rule_id`, `calendar_dates.service_id`, `shape_id` or `trip_id` is now reported as missing** (`BKR_019`, `CLD_001`, `SHP_001`, `TRP_001`, Critical). The checks tested the untrimmed value, so `" "` got only the whitespace finding `DQ_016`; MobilityData reports the same rows as `missing_required_field`. A whitespace-only `trip_id` also no longer adds a K3 "trip code ' ' repeats" `TRP_001` or an `XFL_002` (trip without times), as an empty one did not. Only feeds with such values change.

- **`line` is now the line an editor shows, in every file.** Findings counted only the stored rows, so a finding below a blank line, a row of empty fields or a repeated header pointed one line too high for each of them, and the same for each line break inside a quoted value above it. The number is now the file line on which the row starts. Counts and scores are unchanged; `line` values change only in feeds with such lines.
- **A blank line before the header of `stop_times.txt`** made the CLI read the header as a data row and report a false `ARC_034`.
- **False findings in a `stop_times.txt` over 4 MB with a line break inside a quoted value.** The CLI splits the file between CPU cores and could cut it inside such a value: the halves were read as rows of their own (`ARC_013`, `ARC_033`, `STM_003`, unknown trips), and the result depended on the number of cores. Cuts are now only at row ends outside quotes. A trip is also no longer split at a blank line. Speed is unchanged.
- **`STM_036` no longer calls a trip scattered because of blank lines.** Since line numbers count blank lines, a trip whose rows were separated only by blank lines looked spread over `stop_times.txt` (3 corpus feeds, one with a blank line after every row). The check now looks at which trip each data row belongs to, in file order; the reported lines are still editor lines.
- **`STM_036` and `ARC_033` numbers no longer depend on the number of CPU cores.** When the rows of a trip are spread over `stop_times.txt`, the pieces read in parallel could report the same trip twice, miss a trip that goes backwards exactly where the file was cut, or name the wrong previous stop: one feed showed 55,994 trips instead of 55,901. `ARC_033` filled its 100 value groups per piece instead of per file. The CLI now reports what a single reader reports.
- **A `stop_times.txt` over 4 MB with CR-only line ends could still be cut inside a row** when the CLI split it between CPU cores, and a CR inside a quoted value was counted as a line, so `line` drifted below it. Cuts now end at a CR as well, and `line` matches a single reader.
- **The CLI read a `stop_times.txt` with CR-only line ends as empty.** Its rows were not checked and every trip looked as if it had no stops; the website read the same file correctly. `ARC_026` still reports the line ends.
- **`TRF_005` counted one row twice** when `transfer_type` is 2 and `min_transfer_time` is not a valid number: once as invalid and once as missing. The row count in its summary is now the number of rows.
- **The planner cards of `SHP_012`, `SHP_024` and `GEO_009` showed the wrong trip.** When trips with different stops share one shape, the card text named the shape's example trip (smallest trip code) while the map and the stop list showed another trip; on a real feed the text said "05:30" for a stop that only the 05:45 trip serves. The text, the stop list and the map now take their trip from one place: the finding's own trip (`SHP_024`), and for `SHP_012` a new `details.trip_id`, the first trip in the file that serves the first listed far stop. `GEO_009` cards showed the stop's example trip, which in the local corpus ran on another shape than the finding's in 1,682 of 3,123 findings (43 of 831 feeds): the map drew that trip passing the stop next to the far shape. `GEO_009` now carries `details.trip_id`, the trip on the finding's shape with the earliest departure at the stop (the one `example_dep` already named), and the card draws and lists it. Counts are unchanged.
- **Shape and stop cards on the planner page showed no route badges in their header.** The header took routes only from route findings, trip findings and `details.route_id`; shape and stop findings list their routes in `details.routes` and the trip in `details.trip_id`, so `SHP_*`, `GEO_009`, `STP_017`, `VAT_002`/`007` and similar cards had an empty badge row. The header now reads the finding's trip, else its listed routes.
- **`GEO_009` and `SHP_024` read as one faulty trip.** Both report a stop once per shape, and `GEO_009`'s message gave one example ("e.g. the trip departing 06:10") while every trip on the shape was concerned; on a real feed all 65 trips at the stop. `GEO_009` now says "on 65 trips, the first departing 06:10" when more than one trip is concerned (the Turkish text likewise) and carries `details.affected_trip_count`; `SHP_024` carries `details.shape_trip_count` (trips serving the stop with the shape) and `details.affected_trip_count` (those whose distance points off). The planner cards say the problem is not on one trip but on all of them, or on k of n. Counts and scores are unchanged.

### Added
- **`NTC_001`–`NTC_012`: rider notices are checked (676 rules, new group `NTC`, #205).** `notices.txt`: `notice_id` empty or repeated (`NTC_001`), `display_text` empty (`NTC_002`) or 250 characters or longer (`NTC_012`). `notice_assignments.txt`: file missing while `notices.txt` is provided, with or without records (`NTC_003`), `notice_id` empty or undefined (`NTC_004`), `table_name` empty or not `routes`, `trips` or `trip_segments` (`NTC_005`), `record_id` empty or not in that table (`NTC_006`). `trip_segments.txt`: `trip_segment_id` empty or repeated (`NTC_007`), `trip_id` empty or undefined (`NTC_008`), a stop sequence empty or not a non-negative integer (`NTC_009`), not in the trip's `stop_times.txt` rows (`NTC_010`), or the last before the first (`NTC_011`; equal values are valid). All are Critical·Spec and block publication, except `NTC_012`, a recommendation (Low, Quality). `DQ_021` now also reports an exact repeated row of `notice_assignments.txt`. MobilityData's validator has no notice for these files yet.
- **`AGN_021`: agency contact fields are empty (662 rules).** One finding per agency whose `agency_phone`, `agency_email` and `agency_fare_url` are all empty or have no column, so riders cannot reach it from the feed. GTFS Best Practices says each "should be included unless" there is no such contact (fare URL: unless fare-free); the feed cannot show that exception, so the rule is Info and unscored. Requiring all three keeps it to 279 of 1,455 local feeds; any one empty matched 1,400. MobilityData has no notice for these fields.
- **`TRP_038`: `trip_headsign` begins with "To" or "Towards" (663 rules).** GTFS Best Practices: "Do not begin a headsign with the words To or Towards." Whole first word, any case, followed by a destination (`Toronto`, a lone `To` do not count). One finding per route with the number of such trips. Low, Quality. MobilityData has no such notice.
- **`TRP_039`: `trip_headsign` only repeats the route name (664 rules).** GTFS Best Practices: "Do not provide route names (matching `route_short_name` and `route_long_name`) in the `trip_headsign` or `stop_headsign` fields." The whole value must match, ignoring case and extra whitespace. A long name may itself be the destination ("Montecito"), so a long-name match counts only when both directions of the route show it. One finding per route with the number of such trips. Low, Quality. `stop_headsign` is not checked. In 832 local feeds the short name matches in 9 and the long name, in both directions, in 1.
- **`TRP_037`: a trip no rider can travel on (661 rules).** In `stop_sequence` order the trip has no stop that allows boarding (`pickup_type` ≠ 1) followed by a later stop that allows alighting (`drop_off_type` ≠ 1): no boarding anywhere, no alighting anywhere, or boarding only after the last alighting. MobilityData's `unusable_trip` only checks for trips with fewer than two stop times (`STM_033`). Trips with continuous pickup/drop-off or Flex windows are left out. Low·Quality, one feed summary with counts by kind and the first five trips with their boarding pattern. In 782 local feeds (1.05 M trips) only five Amtrak trips match.
- **`FRL_010` and `FPD_008`: an empty `fare_rules.fare_id` or `fare_products.fare_product_id` (660 rules).** Both fields are Required, and MobilityData reports an empty value as `missing_required_field`. An empty `fare_rules.fare_id` produced no finding at all: the rule applied to no fare and every fare check skipped the row. An empty `fare_product_id` showed only as `FLG_001` on a `fare_leg_rules` row that pointed to the lost product. Both are Critical·Spec, one summary per file with the row count and the first five lines; a whitespace-only value counts as empty, and an absent column stays `ARC_025`'s finding. `FRL_001` no longer reports a whitespace-only `fare_id` as an undefined fare.

### Changed
- **`STM_014`/`OPR_008` measure a segment on the feed's own `shape_dist_traveled` first.** The value is turned into shape kilometres through `shapes.txt`'s distances (no unit is guessed) and used only when the place it names is within 100 m of the stop; otherwise the shape projection with its 4× guard, then the straight line, as before. A U-turn between the two sides of a divided road (stops 33 m apart, 2.4 km driven in 55 s) was invisible before. `STM_014`'s `distance_*_meters` now give the distance the speed was computed from. Feeds with such segments get more `STM_014`/`OPR_008` findings.
- `PTH_016` (exit gate defined as bidirectional), `STM_048` and `STM_049` (after-midnight times written as `00:xx`, between stops or within one row) and `PTH_012` (platform not reachable from any entrance) are now **Critical** instead of High. The spec says exit gates "must not be bidirectional", that times after midnight are entered above 24:00:00 (read literally, `00:xx` makes the trip go back in time), and that each platform "must be connected" to an entrance; MobilityData reports them as ERROR. They are Spec, so they now block publication; in corpus run 41 up to 17 more feeds become unpublishable. `SHP_028` (mostly rounding of `shape_dist_traveled`), `ARC_030`, `ARC_033` (the data stays readable) and `GEO_022` (Quality) are unchanged. `STM_049` changes no feed's publishability in run 41.
- `TRN_004` (translation `record_id` not found), `TRF_017` (transfer trip not on the given route), `STP_010` (`parent_station` is not a station), `AGN_005` (agencies with different timezones), `LOC_011` (invalid polygon in `locations.geojson`) and `LOC_001` (Flex location that is not a Polygon or MultiPolygon) are now **Critical** instead of High (`AGN_005`: Medium). Each is a dangling reference or a rule the spec states with "must"; MobilityData reports all as ERROR. `TRF_017` also suppressed `XFL_020`, which reports the same mismatch as Critical. They are Spec, so they now block publication; in the 4,574 feeds of corpus run 41, 4 more feeds become unpublishable.
- `TRN_003` (empty or invalid `translations.language`), `TRN_017` (`stop_times` translation without `record_sub_id`), `FTR_009` (`transfer_count` missing within one leg group), `FTR_011` (`duration_limit` without `duration_limit_type`) and `TFR_005` (overlapping timeframes in one group and service) are now **Critical** instead of Medium. Each is a missing required or conditionally required field, or an overlap the spec says "must not" happen; MobilityData reports all as ERROR. They are Spec, so they now block publication. In the 4,574 feeds of corpus run 41 one more feed becomes unpublishable (empty `language` on 200 translation rows); the other affected feeds already were. Medium rules on optional fields (bad URL, color, number range) are unchanged.
- `TRN_015` (`translations.txt` row with neither `record_id` nor `field_value`) and `TRP_019` (empty `shape_id` on a trip with continuous pickup or drop-off) are now **Critical** instead of High. Both are a missing conditionally required field, like `BKR_007`–`010`; MobilityData reports them as `missing_required_field` ERROR. Both are Spec, so they now block publication; no local feed has either.
- `TFR_003` (a `timeframes.txt` time that is not a valid `HH:MM:SS`) and `TRF_004` (`transfers.transfer_type` outside 0–5 or not a number) are now **Critical** instead of High. `TFR_003` was milder than `TFR_006`/`TFR_007`, other time errors in the same file that are Critical; `transfer_type` is Required, and an invalid value of a required enum is Critical (`RTS_004`, `BKR_016`). MobilityData reports them as `invalid_time` / `unexpected_enum_value` ERROR. Both are Spec, so they now block publication; no local feed has such a value.
- `FIN_005` (`feed_start_date` is not a valid `YYYYMMDD` date) and `FIN_006` (the same for `feed_end_date`) are now **Critical** instead of Medium and High. Both run the same date check, MobilityData reports both as `invalid_date` ERROR, and the date-format rule `CLD_002` is Critical. Both are Spec, so they now block publication; in 1,360 local feeds with `feed_info.txt` only one has such a date, and it was already unpublishable. `FIN_006`'s title no longer says "or past": an expired end date is `FIN_010`.
- `BKR_010` (`prior_notice_start_day` set without `prior_notice_start_time`) is now **Critical** instead of High, like the other conditionally required booking fields (`BKR_007`/`008`/`009`). MobilityData reports it as `missing_prior_notice_start_time` ERROR. It is Spec, so it now blocks publication; none of the 28 local feeds with `booking_rules.txt` has it. The rules for a forbidden booking field (`BKR_001`/`003`/`004`/`005`/`012`/`013`/`014`) stay below Critical: an extra field does not break a consumer.
- `BKR_023` (a `prior_notice_*` number that is not an integer) and `BKR_025` (a `prior_notice_*` time that is not a valid time) are now **Critical** instead of Medium. MobilityData reports them as `invalid_integer` / `invalid_time` ERROR, and our other type rules for times, dates and headways are Critical. Both are Spec, so they now block publication; none of the 28 local feeds with `booking_rules.txt` has such a value.
- `FRQ_011` (overlapping `frequencies.txt` periods of one trip) is now **Critical** instead of High. The spec says headways of one trip "must not overlap"; MobilityData reports it as `overlapping_frequency` (and a repeated `start_time` as `duplicate_key`) ERROR. The rule is Spec, so it now blocks publication: in 1,455 local feeds it fires in 3, and one of them had no other Critical finding.
- `TRP_004` (`trips.shape_id` not in `shapes.txt`) is now **Critical** instead of High. `shape_id` is a foreign ID into `shapes.shape_id`; MobilityData reports a dangling one as `foreign_key_violation` ERROR. The rule is Spec, so it now blocks publication: in 1,455 local feeds it fires in 4, none of which had another Critical finding.
- `RTS_021` (`route_short_name` longer than 6 characters) is now an **Interop** rule with authority `GOOGLE_TRANSIT_INTEROP` instead of Quality / `PROJECT_QUALITY`, like the other Google Transit rules (`GGL_001`, `GGL_002`, `STM_042`). The 6-character limit is Google's alone; the Reference only recommends 12 (`RTS_010`). Its penalty now counts in the Interop score (30%) instead of Quality (20%), and it appears in the R8 interoperability report. On 834 local feeds, 12 have it: overall score −0.2 to −0.8 (mean −0.47); findings, exit codes and publishability are unchanged.
- The authority source of `DQ_018`, `DQ_019`, `STP_040`, `ARC_028`, `RTS_022` and `FIN_020` is now `GTFS_BEST_PRACTICE` instead of `PROJECT_QUALITY` in the rule list: each implements an item of the GTFS Schedule Best Practices (Mixed Case; no generic "Station"/"Stop" in `stop_name`; a permanent `.zip` URL; `route_long_name` not containing `route_short_name`; valid for the next 7 days). They stay Quality, so scores and findings are unchanged.
- `FIN_012` (`feed_start_date` after `feed_end_date`) is now **High** instead of Low. MobilityData reports it as `start_and_end_range_out_of_order` ERROR. It stays below Critical, so it does not block publication: `feed_info.txt` dates are optional and do not decide service days.
- `STM_032` (duplicate `stop_sequence` within a trip) is now **Critical** instead of Low. It breaks the `stop_times.txt` primary key `(trip_id, stop_sequence)`; MobilityData reports it as `duplicate_key` ERROR and our other primary-key duplicates (`STP_001`, `TRP_001`, `SHP_008`, …) are Critical. Because the rule is Spec, a feed with even one such duplicate is now not publishable: on the 17 corpus feeds with this finding, 7 turn from publishable to not publishable.
- `STM_056` now says when the same stop is entered twice in a row ("stop 'X' is listed twice in a row") instead of only reporting that the shape distance does not increase; the finding count is unchanged.

- **A repeated `stop_id`, `route_id` or `trip_id` is no longer charged twice in the score.** Each gives its own critical rule (`STP_001`, `RTS_001`, `TRP_001`) and a `DQ_021` (high) on the same file; both lowered the Spec score. With that rule present, the `DQ_021` finding on `stops.txt`, `routes.txt` or `trips.txt` now stays in the report but leaves the R5 score; `DQ_021` on other files is still scored. Publication score and verdict are unchanged. In the last corpus run 27 of 4,574 feeds are concerned; their overall score rises by about 1 to 3 points.
- **`TRP_026` comes once per calendar, not once per trip.** Every trip of a calendar without a service date is concerned, so the calendar is the thing to fix: one feed had 116,387 findings for 6,077 calendars. The finding stays on the calendar's first trip in `trips.txt` and carries `details.affected_trips`, `details.example_trips` (first 10) and, for more than one trip, `details.instance_count`; the message gives the trip count. Scores, R9 counts and the agency breakdown's `affected_entity_count` are unchanged; `finding_count`, `analytics_notice_count` and the report lists count findings, so they drop. A calendar with a whitespace-join trip keeps one finding per trip. With the `STM_003`/`STM_004` changes (all its times are `HH:MM`, so they become one finding each), that feed takes 0.7 s instead of 4.7 s, 0.6 GB instead of 1.5 GB, and its JSON report is 31 MB instead of 573 MB.
- **`STM_003` and `STM_004` come once per trip, not once per row.** A trip with every time written as `HH:MM` gave one finding per stop: 296,343 findings in one feed, 465,548 in another, most of the report's size and time. The malformed rows of a trip that follow one another in the file now give one finding at the first of them, with the number of rows in `details.instance_count`; a trip whose rows are spread over the file gives one per run. Scores, R9 counts, the agency breakdown's `affected_entity_count` and the findings these two rules hold back (`blocks`, per trip) are unchanged; `finding_count`, `spec_notice_count` and the R2 list count findings, so they drop. When the field is malformed on every row of `stop_times.txt` and more than one trip is concerned, the trip findings give way to one feed-wide finding with `details.affected_rows`, `details.trip_count` and the first 10 trips as `example_<i>_*`; every trip is broken then, so it holds back exactly what the trip findings held back, and the agency breakdown still counts its rows under each trip's agency, so every agency's filter keeps it. The planner card still counts stop times. The findings are built after the file is read, from a small record per trip. On that feed the CLI takes 1.6 s instead of 3.4 s and 0.78 GB instead of 1.3 GB.
- **`LIC_007` is now a Spec rule of medium severity (was Quality, info) and also reports SPDX expressions.** `licenses.txt` is part of the adopted GTFS reference (google/transit#607, revised November 26, 2026), whose `license_spdx_id` has the type SPDX ID with its valid values in the SPDX License List. An expression such as `MIT OR Apache-2.0` is not one identifier and was skipped before. It does not block publication: the list is pinned (3.29.0), so an identifier added later would be unknown here. The spec catalogue now follows that revision (148 of 148 measurable prose provisions). No feed in the last corpus run has this finding.
- **DQ_020 no longer counts on-demand (GTFS-Flex) trips.** A trip with at least one stop_times row naming a `location_id` or `location_group_id`, mixed fixed-stop trips included, has no fixed destination to sign, so an empty `trip_headsign` on it is no longer reported (as proposed in MobilityData gtfs-validator issue #2319; MobilityData 9.0.1 still reports it). Measured on 87 Flex feeds of the MobilityData corpus: the notice disappears on 66, its count drops on 18 and is unchanged on 3; feeds without Flex trips are not affected.
- **The ZIP reader is our own `gtfszip` crate; `zip` and `flate2` are no longer engine dependencies.** `gtfszip` is a new crate in this workspace with no dependencies, and it reads every archive in the CLI, the Rust library and the browser. Reports are identical on the 831-archive corpus except for the library detail of an unreadable ZIP, which is now worded by `gtfszip` (`invalid ZIP archive: file is too short for an end record` instead of `invalid Zip archive: Could not find EOCD`); the fatal code and the diagnosis are unchanged. Like the `zip` crate and MobilityData, `gtfszip` opens an archive with bytes after its end record (web servers append HTML pages, CRLF or NUL bytes; 45 feeds in the MobilityData corpus), and an entry whose attribute field is all zero has no Unix permissions, so ARC_027 stays silent on it. CLI time on 4 CPUs: +0.9% on an 86 MB feed, +1.2% on BODS. Its DEFLATE decoder keeps the bit buffer in registers while enough input and output remain, which makes decompression 15–50% faster than `miniz_oxide` on Apple M5 (shapes.txt 324 MB, stop_times.txt 414 MB); output matches `miniz_oxide` byte for byte on all 10,193 compressed entries of the local corpus.
- **The browser reads a dropped ZIP straight from the file.** The Memory64 (wasm64) engine reads byte ranges from the dropped file instead of first copying the whole archive into memory. BODS: peak WASM memory 13.09 → 12.12 GB and about 2.3% slower; an 86 MB feed is unchanged within 1%. URL loads and the wasm32 engines still read the archive into memory.
- **Less browser memory at the end of a large run.** Rule aggregation and the combined K1–K5 finding list are allocated at their final size: BODS peak WASM memory 12.99 → 12.46 GB.

## [0.25.0] - 2026-12-07

Highlights. **23 new rules (658):** twenty GTFS-JP quality checks (`JPN_034` to `JPN_053`) from the GTFS-JP v4 text, `AGN_020` (text besides a phone number), and `ARC_038` / `ARC_039` for file names that appear twice in the ZIP. **Browser:** ZIP files up to 4 GiB open, and the largest feed needs 2.8 GB less memory. **CLI:** large `shapes.txt` is decompressed on a background thread. `ARC_026` now gives the line and kind of the bad line ending, and `serde_json` is updated for RUSTSEC-2026-0649/0650.

### Added

- **`AGN_020` text besides the phone number (636 rules).** The GTFS reference permits dialable text in `agency_phone` (`503-238-RIDE`) and forbids any other text (`503-238-7433 INFO`). Letters are reported when the number is whole without them in its country's numbering plan and dialing them gives no valid number. Low severity, Spec; such values were `AGN_007` before. The numbering plans come from Google's libphonenumber (Apache-2.0).

- **Four GTFS-JP quality hints: `JPN_034`, `JPN_035`, `JPN_036`, `JPN_037` (640 rules).** For feeds detected as GTFS-JP: weekday services that run as usual on Japanese national holidays with no `calendar_dates.txt` row (`JPN_034`; the holiday table covers 2000–2099 with 振替休日 and 国民の休日, equinoxes only for announced years), `jp_trip_desc_symbol` without `jp_trip_desc` (`JPN_035`), one stop name with different `ja-Hrkt` readings (`JPN_036`), and English stop names that translate a word instead of romanizing it (`JPN_037`). All low severity, Quality, one finding per feed (`JPN_036`: per stop name).

- **GTFS-JP findings point at the right place.** `JPN_045`, `JPN_050` and `JPN_051` give one finding per file (URLs in stops.txt or feed_info.txt were reported under `agency.txt`/`agency_url`); `JPN_052` names the colour field that is missing; `JPN_048` reads `record_sub_id` as a number (`001` is stop_sequence 1); `JPN_034` lists every weekday service that runs on the missed holidays. `JPN_044` recognises dates written with spaces or Japanese separators, including MLIT's own example `2025 年 4 月 1 日改正ダイヤ`, and Japanese era dates such as `令和7年4月1日` and `R7.4.1`.
- **`ARC_038` same file name more than once in the ZIP (657 rules).** An archive whose central directory lists, for example, `stops.txt` twice was read silently with one of the copies; other tools may read the other one. `JPN_034` no longer says that no holiday is handled when another weekday service handles them.
- **Duplicate ZIP file names: the first copy is read, and `ARC_039` (658 rules) reports identical copies.** Every stage now reads the first central-directory copy of a duplicated name, as the MobilityData validator does (the last copy was read before). Copies are compared byte for byte: `ARC_038` (medium) reports names whose copies differ, `ARC_039` (low) names whose copies are identical, each listing its file names. Archives without duplicate names are read exactly as before.
- **GTFS-JP checks fixed after a code review.** `JPN_034` now looks at each weekday service's own exceptions: a `calendar_dates.txt` row for one service no longer hides another weekday service that runs as usual on the holiday (623 GTFS-JP sample feeds, v4: 120 → 170 feeds). `JPN_048` checks `stop_headsign` row by row; one record-based English translation no longer silences the whole field. `JPN_044` accepts a separated date such as `2026-04-01` only when it is a real calendar date (`2026-02-30` is not). `JPN_045` and `JPN_050` point at `attributions.txt` / `attribution_phone` when the number is there.
- **`JPN_008` and `JPN_009` report one finding per distinct name instead of per route or trip.** One value-based `ja-Hrkt` translation row covers every route or trip with that name, so per-trip findings mostly repeated the same gap (one feed: 28,288 findings for 150 headsigns). The `JPN_008` fix text no longer says `route_long_name` when the gap is in `route_short_name`.
- **Four more GTFS-JP checks, `JPN_050` to `JPN_053` (656 rules), from the GTFS-JP v4 text.** Phone numbers with text or full-width digits such as `0574-25-2111(内線249)` (`JPN_050`, §4.13 half-width digits and hyphens); URLs with unencoded non-ASCII characters such as `https://ｗｗｗ.…` (`JPN_051`, §4.10; the GTFS URL type still accepts them); `route_color` and `route_text_color` not set together (`JPN_052`, routes.txt [JP]); and a dash written for the long vowel mark in a reading, `ぶる－こまち` (`JPN_053`).
- **`JPN_048` covers every field v4 recommends translating into English**, not only stop names: `agency_name`, `route_short_name`, `route_long_name`, `trip_headsign`, `stop_headsign` and `organization_name`, one finding per field.
- **`JPN_046` counts enclosed digits (①) and `JPN_047` reads platform numbers in brackets** (`那覇空港(1番のりば)`) and before のりば (`1のりば`).
- **`JPN_049` kanji, digits or Latin letters in kana readings (652 rules).** A `ja-Hrkt` reading such as `しもうはら４`, `Aけいとう` or `せんたー前` breaks search and 50音 sorting by reading; punctuation and brackets that mirror the name are allowed, and readings with no kana at all stay with `JPN_021`.
- **Ten more GTFS-JP checks, `JPN_039` to `JPN_048` (651 rules).** Stops outside Japan (`JPN_039`) and platform numbers in stop names (`JPN_047`), low severity; and information-level hints: v4 recommended fields missing (`JPN_040`), half-width katakana readings (`JPN_041`), fields v4 marks as not needed (`JPN_042`), GTFS-Flex files (`JPN_043`), `feed_version` without a date (`JPN_044`), phone numbers without hyphens (`JPN_045`), full-width `platform_code` (`JPN_046`) and missing English stop names (`JPN_048`). `JPN_040`, `JPN_042`, `JPN_044` and `JPN_048` run only with the explicit v4 profile.

- **ZIP files over 2 GiB open in the browser.** With Memory64 (wasm64) a dropped file can be up to 4 GiB; it is read into the engine in 256 MB pieces, because Chrome cannot read or transfer 2 GiB or more at once. A URL load stays limited to 2 GiB and above that shows a download link to drop the file instead. Great Britain-wide BODS (2.16 GB) opens in about 6.5 minutes.
- **Less browser memory on large feeds.** The shape point index is one flat array (−763 MB on BODS), and the browser keeps only shape segments longer than 1 km, the lowest accepted jump threshold, instead of all of them (−2 GB on BODS). BODS peak WASM memory: 15.8 → 13.0 GB.

### Changed

- **`JPN_032` checks the 法人番号 check digit** in the GTFS-JP V3 profile; the new low-severity hint **`JPN_038` (641 rules)** reports the same mistyped digit in the V4 and automatic profiles, where any `agency_id` is allowed.
- **`ARC_002` and `ARC_003` name Shift_JIS as the likely cause** when a file that is not UTF-8 reads as Shift_JIS, the encoding Japanese Excel saves CSV in. Counts and severity are unchanged.
- **`STP_044` knows Japanese platform words.** `platform_code` values with 番線, のりば, 乗り場, 乗場 or ホーム are reported like `Gleis 5`.
- **Four rules now cover their whole provision.** `TRN_009` also reports `record_sub_id` with `field_value`, `STM_039` a pickup/drop-off window with only one end, `STM_041` `location_id` with `location_group_id`, and `TRF_015` is a Spec rule (was Quality). No feed in the corpus has these errors.
- **`TRF_013` is now a Spec rule and blocks publication; `PTH_014` is medium (was critical).** The GTFS reference requires `from_trip_id` and `to_trip_id` for `transfer_type` 4 and 5; it does not forbid a pathway between two stations.
- **`STM_024` finds different `shape_dist_traveled` units by the stops' places on the line** and is now a Spec rule of medium severity (was Quality, info): the GTFS reference requires the same units in `stop_times.txt` and `shapes.txt`. It compared the two totals, which accused trips that run only a part of their shape and missed kilometres against miles. Each stop is now placed on its trip's shape and the two distances there are compared; no unit is guessed.
- **`ARC_026` gives the line and the kind of the first bad line ending.** The finding now carries the line number (header = 1) and `CR` (a carriage return not followed by a line feed, including one at the end of the file) or `CRCRLF` (two or more carriage returns before a line feed) in `observed_value` and `details.line_ending`; it was the fixed text `CR not followed by LF`. Still one finding per file; counts and severity are unchanged.
- **Large `shapes.txt` is decompressed on a background thread in the CLI.** On a feed with 70.6 million shape points (3.7 GB) validation took 35.9 s instead of 41.3 s locally, with the same output and memory. The browser build is unchanged.
- **`ARC_012` names a possible cause.** When rows have more columns than the header, the message adds the cause the rows show: a comma in a text column without quotation marks, coordinates written with a decimal comma, or an extra comma at the end of the row. Counts and severity are unchanged.
- **`AGN_007` and `BKR_022` accept phone numbers as they are written locally.** Separators such as `02/530 16 24`, short numbers (`311`), extensions (`ext. 555`) and lettered numbers repeated in digits (`626-PARK (7275)`) were refused. A value is now refused when it cannot be one number to dial: text around the number, two numbers, or no number.

### Fixed

- **`SHP_005` counted decreasing points as shapes.** The summary said "decreases in 56500 shapes" for a feed with 668 shapes; it now counts distinct `shape_id`s (`observed_value` and `details.affected_shapes` too).
- **Spec field catalogue:** `licenses.txt` now comes from gtfs.org, which published it; the temporary copy in `spec-audit/extract_fields.py` is removed. The regenerated catalogue also records `min_transfer_time` as Conditionally Required (required when `transfer_type=2`), which `TRF_005` already checks.

## [0.24.0] - 2026-12-03

Highlights. **Large feeds:** the two largest feeds in the corpus use 2 to 3 GiB less memory and finish faster than MobilityData 9.0.1 on the same machine. **Five new rules (635):** `STP_049`, `STP_050`, `CAL_026`, `AGN_019` and `TRP_036` (duplicate trips). "Today" is now the date in the feed's own timezone, and `VAT_001`, `SHP_016` and `TRF_020` are more accurate.

### Added

- **`STP_049` stop timezone ignored (632 rules).** A location with a `parent_station` inherits the station's timezone and ignores its own `stop_timezone`; the rule reports when that own value differs from the inherited one (the nearest ancestor's `stop_timezone`, else `agency_timezone`). Unlike MobilityData 9.0 `parent_station_missing_timezone`, it stays silent when the own value equals the agency timezone (no effect) and also reports a station and stop that both set different timezones. Low severity, Quality class, one feed summary. No case in the 829-feed corpus; preventive.
- **`STP_050` stop visit with neither boarding nor alighting (633 rules).** A `stop_times.txt` row with `pickup_type=1` and `drop_off_type=1` (empty = 0) is a stop where riders can neither board nor alight (MobilityData PR #2255 definition). It is mostly deliberate — rail stations passed without stopping, bus rest stops, depot runs — so it is INFO and one feed summary rather than one notice per row; details split the rows into first, middle and last stops and count stops unusable on every visit versus only on some. Corpus: 33 of 834 feeds, 1.35 M rows.
- **`CAL_026` feed validity period extends beyond the service window (634 rules).** Reported when `feed_start_date` is more than 14 days before the first service day, or `feed_end_date` more than 14 days after the last (service window = active days of services with trips; the opposite direction of `CAL_014`). Same definition as MobilityData 8.0 `feed_valid_beyond_total_service_window`, which MobilityData has deprecated, so this is a project Quality rule. INFO, one feed notice. Corpus: 32 of 711 feeds with feed_info dates, many of them Japanese feeds ending on the fiscal year end (31 March).
- **`AGN_019` agency_timezone far from the stops' location (635 rules).** The expected offset is the median stop longitude / 15 hours; the zone's January or July offset (whichever is closer) must be within 1.75 hours, measured around the 24-hour circle. A coarse heuristic for gross mistakes (MobilityData issue #2171): in the 830-feed corpus it flags 3 feeds, all real (Ghana stops with America/New_York, FlixBus Türkiye with UTC, Washington DC with America/Los_Angeles). Low severity, Quality, one feed notice. In WASM the offset comes from the host's `Intl`, so the SDK does not ship timezone tables.
- **`TRP_036` duplicate trips.** Two trips with the same stops in the same order and the same arrival and departure times whose services share at least one active day, so a rider would see the same departure twice. Close to MobilityData gtfs-validator 9.0 `duplicate_trips`, with two deliberate differences: MD compares the `service_id` string, which hides copies placed in two services running on the same days, and ignores `frequencies.txt`; here frequency-based trips are duplicates only when their time windows overlap, so a template split by time of day is not reported. `route_id`, `direction_id` and `trip_short_name` are not part of the key; trips with a stop time lacking `stop_id` are skipped. Low severity, Quality class. Reported as one feed summary with the group, extra-record, cross-route, frequency and single-day counts and the first five groups as examples. Only service days from the validation date on count: a shared day in the past shows a rider nothing (in the corpus, stale `calendar_dates` holidays years before the calendar produced findings in 41 of 95 sampled feeds; 33,132 → 13,053 extra records).

### Changed

- **`OPR_019` / `OPR_020` leave exact copies to `TRP_036`.** They still report the same operational trip (direction, `trip_short_name`, first departure, stop sequence) active from two services on one day, but only when the services carry different timetables for it, e.g. an old and a new timetable overlapping. An exact copy is now `TRP_036`'s finding, so it is no longer reported twice; these counts drop on feeds with copied trips.
- **"Today" is now the current date in the feed's `agency_timezone`.** Date-relative rules (for example `CAL_009`, `CAL_013`, `CAL_024`, `DQ_005`, `TRP_023`) previously used the validating machine's local date (the browser's on the website), so the same feed could be judged a day apart depending on where it was validated. The machine's local date is still used when the feed has no valid `agency_timezone`; `--today` (CLI), `validate_with_today` (SDK) and the Python `today` argument are used verbatim as before. The result carries the resolved date and zone as the additive fields `validation_date` and `validation_timezone`; in `--compact-json`, `validation_date` and `analysis.today` now report this feed-local date.
- **`SHP_016` no longer calls a shape reversed when a trip runs along it.** The rule said "drawn in reverse" whenever every trip's first stop fell in the second half of its shape, which also happens when a trip uses only a middle stretch of a much longer shape (GB rail, Preston → Crewe on a Carstairs → Rugby shape). A shape is now reversed only if no trip on it has its last stop (reliably projected, within 500 m) further along the shape than its first. Measured on 27 local feeds: 283 → 203 findings; 74 of the 80 dropped shapes have trips running forward; the other 6 are zig-zag or two-way shapes. On a feed with many real reversed shapes (NTD 50060, Champaign-Urbana): 110 → 103, all 7 dropped run forward and the 103 reversed shapes remain. `SHP_017` (stop order against the shape) now checks those shapes: 226 → 244.
- **`AGN_019` no longer blames the timezone alone.** The rule cannot tell which side is wrong: in Chatham Area Transit (Savannah) the timezone is right and the stop coordinates are broken (median longitude +0.49). The message now says the timezone and the stops' location disagree, either the timezone or the coordinates are wrong, and the remediation asks to check both. Counts do not change.
- **`AGN_019` also checks the zone's principal location.** A zone can legally cover places far from its solar time: Bethel, Alaska is 1.79 hours from solar time on `America/Anchorage`. The stops' median longitude must now also be more than 20° from the zone's principal location in tzdb `zone.tab` (Bethel is 12° from Anchorage; the real mistakes in the corpus are 41°–74° away). Zones zone.tab does not list (UTC, `Etc/*`, aliases) are judged on solar time alone. Corpus: 9 → 8 feeds.
- **`TRF_020` also checks `min_transfer_time=0`.** Zero means an instant transfer; it is now reported when the two stops are more than 100 m apart (50 s at 2 m/s). MobilityData 9.0 warns at any distance, which hits producers writing 0 for same-platform transfers. Local corpus: 6 of 515 feeds with transfers change (e.g. mdb-2898: 0 s for 428 m).
- **`STP_020` notes platforms likely published only for GTFS-RT.** An unused platform with a `platform_code` whose station has a served sibling platform (MobilityData gtfs-validator #2262) is still reported, with unchanged severity and counts, but its `details` now carry `rt_platform_parent_station`, `rt_platform_code`, `rt_platform_used_sibling_id` and the feed-wide count `rt_platform_feed_count`; the planner card explains that such platforms often exist for live platform changes (`assigned_stop_id`).
- **`VAT_001` names the same route every time.** Of two routes with nearly the same stops, the one reported depended on the order of an internal table. Pairs are now taken in `route_id` order. On 813 local feeds the output changes on 130, the number of findings on 16 (1,200 → 1,201 over the changed feeds) and no overall score.
- **`SHP_008`, `SHP_023`, `SHP_028` and `SHP_029` skip rows without a `shape_id`.** They treated all such rows as one shape and reported a repeated sequence or distance on it. `SHP_001` already reports the missing id. One feed in the 4,523-feed corpus has such rows (tdg-82547).
- **`STM_025` is one finding when most of the feed is under 10 seconds.** If more than half of the stop-to-stop times are that short (over 50 stop pairs, a median of less than 50 m apart), points along the road were probably written as stops; the rule now says so once instead of once per stop pair. On mdb-2865 259,027 findings become 1 and the report shrinks accordingly. 813 local feeds are unchanged.

### Performance

- **Less memory on feeds with many stops, transfers or shape points.** Rows of `stops.txt`, `transfers.txt`, `pathways.txt` and the other small files share their column names instead of each holding a copy, and the map that lists every shape point is released before the analytics stage. Heap peak on four local feeds: -6% to -35% (mdb-2155 332 → 215 MB, mdb-2519 1,745 → 1,581 MB).
- **Smaller shape points and speed check.** A shape point takes 28 bytes instead of 40 (`shape_dist_traveled` is stored only when the feed has values), and the speed check keeps one map per trip instead of six. Live memory after reading the shapes of mdb-2014: 4.1 → 2.9 GB.
- **Faster stop-to-shape checks.** `SHP_012`, `SHP_016`, `SHP_017`, `GEO_009` and the speed check skip parts of a shape that are certainly too far from the stop; on five local feeds these steps took 8% to 69% less time.
- **Faster speed check and agency breakdown.** Stops and shapes are looked up by number instead of by name for every `stop_times` row: the main loop of the speed check takes 28% to 45% less time on three local feeds, the report stage 24% to 55% less, the VAT checks 25% to 50% less on four.
- **Feeds with long calendars or many stations.** The headway and calendar checks spread each calendar's days once per distinct set of services instead of once per route, and `CAL_024` reads each calendar once instead of once per trip: some calendars run to 2099. `STP_029` and `STP_030` look for stations nearby instead of measuring every stop of the feed. Analytics stage on mdb-1924 (Hong Kong) 13.3 → 1.1 s, on mdb-2933 10.9 → 0.5 s.
- **Memory on large `fare_rules.txt` files.** `FAR_010` built a finding for every conflicting row (1.1 million on mdb-2837) before folding them into one summary; the summary is now built directly. Heap peak on mdb-2837 1,705 → 710 MB, on mdb-2337 and mdb-992 2.3 → 1.3 GB. Summary steps of rules without findings are skipped.
- **Memory on feeds that fill `stop_headsign`, and while reading `stop_times.txt`.** Headsign texts are stored once with a 4-byte number per row instead of a table slot of 33 bytes, the raw text is released before its rows are merged, and `SHP_024` copies the points of one shape at a time. Heap peak on mdb-3358 2,244 → 1,261 MB, on mdb-9 1,393 → 867 MB.
- **Feeds above 15 million `stop_times` rows.** The speed and VAT checks run in the same batch, `SHP_017` keeps results for one shape at a time, and on Linux freed memory is returned to the system around the analytics stage.

Together, measured once per feed on the same CI runner as MobilityData 9.0.1: mdb-3215 (DELFI) 3:24 and 9.5 GiB peak RSS against 3:55 and 10.5 GiB, mdb-2014 (BODS) 6:17 and 12.1 GiB against 7:56 and 12.4 GiB. Before this work the same feeds peaked at 12.6 and 14.3 GiB. Reports are unchanged by all of these.

## [0.23.0] - 2026-11-26

Highlights. **Headway checks (OPR_001/003/005)** now combine every service active on the same service date and model `frequencies.txt` windows. **`licenses.txt`** is recognised and checked by nine new `LIC` rules (630 rules). The CLI JSON output carries a `schema_version`, and releases ship an Intel macOS binary and a `SHA256SUMS` file, used by the new R package (`r/`).

### Added

- **Release assets: Intel macOS binary and `SHA256SUMS`.** Releases now include `gtfs-analyzer-x86_64-macos` and one `SHA256SUMS` file listing the SHA-256 of every archive.
- **R package `gtfsanalyzer` (`r/`).** Runs the CLI from R and returns the verdict, scores and findings as a data frame (`ga_analyze`), compares two feeds (`ga_compare`) and lists the rules (`ga_rules`). Versioned separately from the engine; not yet on CRAN.
- **`licenses.txt` (GTFS Schedule, google/transit#607).** The optional file is now recognised (no longer `ARC_007` unknown file; `ARC_007` counts drop for feeds that ship it) and validated by nine new `LIC` rules: exactly one of `license_spdx_id` / `custom_license_url` per row (`LIC_001`, `LIC_002`), unknown or `.txt`-suffixed `licensed_table_name` (`LIC_003`), duplicate key including blank feed-wide rows (`LIC_004`), named table absent from the feed (`LIC_005`), no feed-wide row (`LIC_006`), SPDX ID not in the pinned SPDX License List 3.29.0, case-insensitive; values with `AND`/`OR`/`WITH` or parentheses are skipped, `LicenseRef-` IDs are reported (`LIC_007`), case or `locations` alias conflict (`LIC_008`), invalid `custom_license_url` (`LIC_009`). `LIC_001`/`002`/`003` mirror the MobilityData gtfs-validator #2270 notices and `LIC_004`/`008` its `duplicate_key` checks.
- **CLI JSON envelope version.** `--json`, `--compact-json` and the fatal-error object now carry `schema_version` (currently `1`); `--json` and the fatal object also carry `engine_version` and `engine_commit`, which `--compact-json` already had. The fields are additive: no existing field changes. `schema_version` increases only when a field is removed, renamed or changes meaning.

### Changed

- **OPR_001/003 planner cards show the representative service date, affected day count and readable service-day descriptions**, alongside the two departures. The number of active service calendars remains visible; raw IDs stay in technical `details`. The feed metrics page explains frequency-window coverage and unevaluated profiles. Copy is available in Turkish, English, Japanese and French; Turkish CLI/Python messages also describe combined-service findings.

### Fixed

- **Daily trip count of `exact_times=1` frequency windows.** `metrics.trip_count` and the average daily trips counted floor((end − start) / headway) runs, one short when the headway does not divide the window evenly (08:00–08:20 every 7 min runs at 08:00, 08:07 and 08:14: 3, not 2). Exact-time windows now count every start + n × headway before `end_time`; `exact_times=0` windows remain the floor estimate.
- **Average daily trips no longer counts calendar days without trips.** `metrics.avg_daily_trips` divided by every date on which any service is active, including services no trip uses; it now divides by the dates on which at least one trip runs. `metrics.active_service_days` is unchanged.
- **OPR_003 no longer reports a sub-minute interval as "0 min".** An interval under one minute is given with two decimals in `observed_value` and the message (15 s → `0.25`); whole-minute intervals are unchanged. The planner card shows such intervals in seconds.
- **Frequency-window gaps and frequency-only OPR_005 averages now use the full service span.** OPR_001 reports a guaranteed lower bound for gaps between a frequency window and a fixed departure, or between two windows; window edges are not claimed as actual trips. The planner omits the trip-pair table for these lower-bound findings. Declared window headways are included in its regular-service suppression check. For OPR_005, the estimated frequency-only mean spans from the first window start to the last window end and divides by the expected departure count, retaining breaks between windows. Overlapping window rates still add. Findings identify the lower-bound or estimated basis in `details`; frequency-derived OPR_005 findings name `frequencies.txt` as their source. Planner and Turkish CLI text state those limits. No corpus comparison was run.
- **Headway checks now interpret `frequencies.txt` without treating template stop times as actual departures.** `exact_times=1` generates departures before the exclusive `end_time`; `exact_times=0` remains an unphased window with its declared headway. OPR_001 evaluates gaps outside such windows, and OPR_003 tests actual fixed pairs. OPR_005 estimates headways for frequency-only profiles from declared rates; mixed scheduled/frequency profiles remain unevaluated and are counted separately in `metrics.headway_coverage`. Invalid or excessively large frequency definitions remain unevaluated. The planner identifies frequency-derived rather than observed values. Findings and analytics scores may change on affected feeds. The separate daily-trip-count calculation is unchanged.
- **OPR_005 now compares the combined departures of services active on each GTFS service-day profile.** One distinct active service set per route/direction contributes one observation to the existing route-type median/MAD baseline; days are not weighted. Calendar exceptions and inactive services are respected. Route findings carry a representative date, affected day count and service IDs in `details`; multi-service findings omit the singular `service_id`. Planner copy and Turkish CLI/Python translation describe the combined profile. Finding counts may change; day-weighted peers remain separate work.
- **OPR_001/003 now evaluate the combined departures of all services active on the same GTFS service date.** Calendar additions and removals are applied through K5; a service with no active date is excluded. Each distinct active service set per route/direction is evaluated once, then a deterministic route representative reports its affected day count and sample date in `details`. A multi-service finding omits `service_id` from JSON; a single-service finding retains its ID. The new score-neutral `metrics.headway_coverage` object reports profile, day and departure counts, including unevaluated profiles. Finding counts and analytics scores may change for feeds with overlapping services.
- **A stop_id that differs from its stops.txt definition only by leading/trailing whitespace no longer makes the feed unpublishable.** `STM_002` (Critical, undefined stop) was still reported in that case, while the same padding on route, trip, service and shape ids had been declared under the file's `DQ_016` root since 2026-09-18. It is now declared there too (`suppressed_derivative_rules`); identities stay raw (#85), and a stop that is missing even after trimming is still `STM_002`. Publishability can change for affected feeds.
- **Calendar findings no longer name calendar.txt when the service is defined only in calendar_dates.txt.** CAL_007, CAL_010, CAL_012, CAL_013, CAL_014, CAL_015, CAL_016, CAL_017 and CAL_021 had `calendar.txt` hard-coded as their file; a feed shipping calendar_dates.txt alone (mdb-1077) was told to fix a file it does not have. They now report calendar_dates.txt (field `date` for CAL_013/CAL_017) when none of the services involved has a calendar.txt row. Finding counts are unchanged.

## [0.22.0] - 2026-11-22

Highlights. **VAT_003** no longer flags planned timetable variants (mdb-1090 23,310 → 2,673 findings; other rules and scores unchanged). **Memory:** large streamed `stop_times.txt`/`shapes.txt` buffers are sized once or trimmed, shape points are no longer copied, and the CLI memory-maps the feed ZIP (mdb-2014 peak 10.5 → 9.5 GB natively; browser shapes step 5.29 → 2.73 GB on mdb-2393). **Python:** new `python -m gtfs_analyzer.summary` command. `url` 2.5.9 for RUSTSEC-2026-0592. SDK `gtfs-sdk` 0.12.0.

### Added

- **Python: `python -m gtfs_analyzer.summary <feed.zip>`** prints a compact JSON summary of a validation (verdict, scores, R9 priorities in engine order with a few examples each, per-rule counts) without recomputing anything; exit 0 summary, 2 fatal, 4 input error. `--expect-version` adds a `version_warning` on mismatch. This moves the Claude plugin's `analyze.py` into the package, because the Claude plugin directory no longer accepts scripts from unverified organizations; the plugin will call this command once it pins the next engine release.

### Changed

- **VAT_003 (trip duration outlier) no longer flags planned timetable variants.** The expected duration is now the median of the same pattern's six nearest schedules by departure (on the 24-hour clock) instead of a fixed time-band median, and a duration that at least two other schedules of the pattern also run (±60 s) counts as a planned variant. Before, a route alternating 47/53 min or drifting 45 → 60 min over the day had its shorter trips flagged against a band median (mdb-1090: 23,310 findings, most of them such variants). Measured: mdb-1090 23,310 → 2,673, mdb-778 2,101 → 81; other rules and scores unchanged; single errors (+5 to +30, −15, −30 min, after midnight, sparse patterns) are still found. Known limits, documented in the rule card and tests: the same wrong duration copied onto three or more schedules, or equal to another legitimate profile's duration, is not reported.

### Fixed

- **Browser memory on very large feeds.** In WebAssembly the streamed `stop_times.txt` and `shapes.txt` row buffers grew by doubling (ZIP-declared sizes are not trusted for capacity), and WASM memory never shrinks, so every doubling's old and new copy stayed in the memory size; mdb-2014 reached ~15 GB in the browser. The browser engine now counts the entry's real lines first (through the same decompression guard) and sizes the buffers once. Measured on mdb-2393: shapes step peak 5.29 → 2.73 GB, reports identical. Native builds are unchanged. K7 also no longer builds the raw and trimmed identity sets for whitespace-derivative suppression when the feed has no `DQ_016` finding, where that step cannot change anything (mdb-2014: ~2.2 GB of WASM memory). The report's shape count no longer collects every shape point into a set sized for the point count (mdb-2014: ~2.2 GB transient for 89.7M points); it marks the interned shape indices instead.
- **Shape points are no longer copied for the shape analytics.** One shared K6 index held every shape point a second time (16 B/point, ~1.4 GB on mdb-2014); it now reads them from the parsed rows, keeping only a range per shape (or sorted row indices when a shape's rows are not consecutive). The speed checks no longer keep every shape's cumulative distances either (8 B/point, ~0.7 GB on mdb-2014): stop positions along each shape are computed shape by shape. The shape-jump checks (GEO_006/GEO_007) no longer get every segment length from K5 in the CLI/SDK pipeline, only the segments above the lowest jump threshold (one f64 per point less, ~0.7 GB on mdb-2014); the browser keeps them all because it re-runs K6 with a new config. SHP_016/SHP_017 likewise no longer keep every shape's cumulative distances (mdb-2014 peak heap was set there). Reports are identical.
- **CLI no longer copies the feed ZIP into memory on Linux/macOS.** The file is memory-mapped read-only, so its pages are file-backed and the kernel can drop them under pressure instead of holding an anonymous copy for the whole run (mdb-2014: 1.9 GB). Stdin, empty files and other platforms read as before; `GTFS_NO_MMAP=1` turns mapping off. The feed file must not be truncated while the analysis runs.
- **Memory on feeds with a large streamed shapes.txt.** ZIP sizes are not trusted, so the shape point list grew by doubling and could keep up to half of its slots empty for the whole run (mdb-2014: 67.1M slots for 40.2M points, 1.07 GB). The slack is now returned after parsing; mdb-2014 peak 10.5 → 9.5 GB, report identical.
- **Memory on feeds with a large streamed stop_times.txt.** The same doubling left the stop_times row list up to half empty until the end of the run; the current mdb-2014 (69.5M rows) held 134.5M slots, 1.49 GB unused through K6, where the peak is. The slack is returned once the index is built; report identical.

## [0.21.0] - 2026-11-19

Highlights. **Less noise:** rules that repeated one cause per trip or row now report once per group, and a summary keeps the score it replaces (`details.instance_count`): `STM_012`, `STM_026` (per route, direction and stop pair), `SHP_025` (per shape), `STM_042` (per headsign value), `DQ_018`/`DQ_019` (per field above 50 findings) and partially filled `STM_017`. On the full catalogue the finding count halved (29.3M → 14.8M) and the reports shrank from 17.5 to 8.7 GB; the grouping leaves every score unchanged, while finding counts for these rules drop accordingly. **Better shape matching:** `SHP_017` matches every stop to all nearby passes of the shape and checks the order along the best path; trips sharing a conflict are counted. **New rules:** `STP_046` and `STP_047` (stops and stations recorded twice; no score weight). **Memory:** feeds with a broken column no longer build millions of findings that are dropped later (mdb-778 8.1 → 1.0 GB, tfs-1014 3.1 → 0.35 GB, mdb-992 3.7 → 2.5 GB); the largest feed in the catalogue (BODS, 59.7 million `stop_times` rows) validates in under 2 minutes. **English messages:** 584 rules show the engine's more detailed English text. SDK `gtfs-sdk` 0.11.0.

### Changed

- `DQ_019` (all-lowercase recommended field) summarises a field with more than 50 findings exactly as `DQ_018` does (one notice per field with the count, distinct values, examples and `instance_count`, so scores do not change). On the corpus the rule reached 166,007 notices in one feed.
- `SHP_017` (stop order conflicts with the shape) matches stops to the shape anew. Each stop gets every position of the shape within 100 m (400 m on rail), one per pass, and the stops must find positions that never go back along the shape; the finding is the first stop that cannot. A loop or a corridor driven twice is now matched correctly instead of raising a false alarm or being skipped as a whole, trips with `shape_dist_traveled` are checked on the geometry too, and a stop more than 100 m off the shape is left to `SHP_012`. The 500 m tolerance and the "recovers within three stops" filter are gone, so a stop clearly behind on a straight shape is now reported. Trips that share a stop pattern are matched once. The finding count changes; the rule has no score weight.
- `STM_042` (unsupported character in stop_headsign) reports one finding per distinct headsign value instead of one per row: the earliest row is kept with its message and context and carries `row_count`, `trip_count`, `example_trips` and `instance_count`, so scores do not change. On the corpus the rule reached 133,331 notices in one feed.
- `SHP_025` (trip distance exceeds the shape's length) reports one finding per shape instead of one per trip. The first exceeding trip in file order keeps its identity, message and context; the finding adds `affected_trip_count`, the first 10 trips in `example_trips` and `instance_count`, so the scores do not change. (`trip_count` stays the number of trips drawn with the shape.) In mdb-2027 the rule produced 208,509 of 244,919 notices.
- `STM_026` (excessive distance between stops) is grouped per route, direction and stop pair exactly as `STM_012` is: the earliest trip's finding is kept and carries the group (`trip_count`, `segment_count`, every trip, `instance_count`). On the corpus the rule reached 106,563 notices in one feed. It has no score weight.
- `STM_012` (unrealistic speed between stops) reports one finding per route, direction and stop pair instead of one per trip. The earliest trip's finding is kept with its identity, message and context and carries the group: `route_id`, `direction_id`, `trip_count`, `segment_count`, every trip in `trips` (split into `trips_2`… above 4,096 characters) and `instance_count`, so the scores do not change. On the corpus the rule reached 422,303 notices in one feed and over 10,000 in 15 feeds.
- A summary notice can carry `details.instance_count`, the number of findings it replaces; the scores (R5 class and overall scores, the publication penalty, R9 affected counts and score deltas) count it as that many instances, so summarising a rule changes the presentation, not the score. The `DQ_018` field summary carries it, so its scores stay what they were with one notice per value. Summaries without the key count once, as before.
- `STM_017` (shape distance missing in stop times) also summarises the partially filled case: when some trips carry `shape_dist_traveled` and more than 50 shape trips lack it, one feed-level notice replaces the trip notices (`details.summary_mode: partial`, the same counts and examples as the feed-wide summary). Fifty or fewer stay trip-level. On the corpus this path wrote up to 172,163 notices in one feed and over 10,000 in 39 feeds. The rule has no score weight, so scores do not change.
- `DQ_018` (all-caps recommended field) summarises a field with more than 50 findings into one notice for that field: `observed_value` carries the real count and `details` the distinct-value count and examples (`message_variant: summary`, `affected_records`, `distinct_values`, `example_values`, `example_ids`). Fields with 50 or fewer findings keep their own notices. On the corpus the rule reached 334,892 notices in one feed and over 10,000 in 100 feeds; a whole field in capitals is a writing convention, not separate errors. The finding count of DQ_018 drops on such feeds; consumers that count DQ_018 notices should read `observed_value` of the summary.
- **More detailed English messages for 584 rules (#201 F5).** These rules now show the engine's
  own English message instead of the shorter `en.ts` template; the engine text names more of the
  finding (stop names and codes, departures, thresholds, row counts). When it names an entity by
  its name or code rather than its id, the id is added at the end — "Route '101' … (id: R1)".
  For 39 of them the message no longer repeats a value that `observed_value` / `expected_value`
  already carry. For example `AGN_011` reads "The feed has 6 agencies; 1 routes have no agency_id — it
  cannot be told which agency runs them." instead of "Multiple agencies present with no
  agency_id." Only English changes; Turkish, Japanese and French are unchanged. Consumers that
  match English message strings must update them. The list is `enEngineMessageRules` in `en.ts`. Four rules keep their
  English template because the engine text would lose information: `FLG_008`, `RTS_031`, `CAL_007`,
  `STP_022`.
- **Engine text is English; Turkish comes from the dictionary like every other language (#201).**
  Rule titles, messages, remediations and fatal errors are written in English in the code. The
  Turkish output (`--lang tr`, the Turkish web app) is unchanged apart from the fixes listed below
  (JPN_033 and AGN_015 now have Turkish text; the CLI config parse error uses the web app's
  wording, "Config ayrıştırma hatası"): it is produced from
  `ui/src/locales/tr.ts`, which maps the engine's English text — exactly for fixed texts, by
  template for texts with values, with fragments for sentence pieces built elsewhere. English,
  Japanese and French output are unchanged. A test now fails on Turkish text in engine code, so a
  new rule is written in English and its Turkish goes into `tr.ts` (see CONTRIBUTING).
- **Turkish words removed from finding values in every language.** About 60 `observed_value`,
  `expected_value` and `details` values were written in Turkish and appeared as such in the
  English, Japanese and French output too. They are now English, for example `(boş)` → `(empty)`,
  `tam sayı` → `integer`, `0 dışında tam sayı` → `non-zero integer`, `0, 1, 2 veya 3` → `0, 1, 2 or 3`
  (`GGL_001` summary), and `OPR_019`/`OPR_020` `details.active_service_patterns` now say `days`
  instead of `gün`. The most common one, `dolu` (expected value of "required" findings), is now
  `non-empty`, and `(dolu)` is `(non-empty)`. `DQ_021` (repeated calendar dates) writes `(+N more dates)`
  instead of `(+N tarih daha)` in `observed_value`. `FRQ_006` `observed_value` writes `(N min)` instead of `(Ndk)`, and the
  `STM_012` speed value over untimed stops writes `km / 0 min` instead of `km / 0 dk`. `GEO_002` `observed_value` is now `(lat,lon) — <distance>km`; the English,
  Japanese and French messages no longer contain the Turkish word "median'dan". Consumers that
  match these exact strings must update them; finding counts, rule IDs and scores are unchanged.
- **Library API (`gtfs-pipeline`): K2 value parsers return `ParseError`.** `k2::common::parse_f64`,
  `parse_u32`, `parse_i32`, `parse_service_date` and `parse_gtfs_time` now return
  `Result<_, ParseError>` instead of `Result<_, String>` (`ParseError` implements `Display`), and
  `make_k2_notice` takes `impl Into<K2Message>`. The whitespace-derivative flag no longer reads the
  message text, so translating messages cannot change it. CLI, JSON output and SDK are unaffected.

### Added

- `SHP_017` (stop order conflicts with the shape) says how many trips share each conflict: it counted only the first trip of a (shape, stop) pair and dropped the rest. The finding gains `conflict_trip_count` and `conflict_example_trips`; counts are unchanged.
- `STP_047` (Low, Quality, no score weight): two station records for the same place — a physical child of station A lies under 2 m from another station B, and A and B are between `stop_too_close_m` (STP_016/017 own closer pairs) and 150 m apart. One finding per station pair. Measured on the corpus: 863 station pairs in 88 feeds, for example "PEPINIERE" / "Pépinière" 30 m apart. `details` carry `other_station_id`, `distance_m`, `example_stop_id` and `stop_to_other_m`. The rule count is now 621.
- `STP_046` (Low, Quality, no score weight): a boardable stop with an empty `parent_station` that lies under 2 m from a station — most likely the station's platform with the link missing. One finding per stop, for the nearest station (ties broken by station code); a fixed 2 m threshold, Null Island skipped. `details` carry `station_id`, `distance_m`, `station_has_platforms` and `stop_used`. It mirrors the empty-parent branch of the upstream gtfs-validator notice `stop_too_close_to_non_parent_station` (PR #2218, not yet released), which also counts stops that have another parent; the counts will therefore differ by design. The rule count is now 620.
- Planner cards for the remaining Fares v2 and Flex rules — stop areas (`SAR_001`–`SAR_004`), networks (`NET_001`–`NET_004`), fare media (`FMD_001`–`FMD_004`), fare leg join rules (`FLJ_001`–`FLJ_004`), areas (`ARS_001`, `ARS_002`), booking rule references (`BKR_015`, `BKR_017`, `BKR_018`), overlapping Flex windows (`PDW_006`) and the GTFS fare rules `FAR_012`, `FAR_013` and `GGL_002` — name the record behind the finding (and the trip for a stop time row); the feed summaries `AGN_005`, `AGN_011`, `AGN_017`, `FIN_013`, `TRN_001`, `TRN_016`, `CLD_003` and `GGL_001` show their values, counts and examples. These findings gain the row's fields as `details` keys (`BKR_017`/`BKR_018`: `trip_id`, `stop_sequence`; `PDW_006`: `zone`; `FAR_013`: `example_amount`, `example_currency`); counts are unchanged. Rules about a missing file or a single feed field (`JPN_004`, `JPN_007`, `FIN_001`, `FIN_007`, `FIN_014`, `FIN_018`, `FRL_006`) and `FAR_010` keep the general card.
- Planner cards for the level rules (`LVL_001`–`LVL_008`) name the level by its name, code and index (and the stop for `LVL_006`); the fare leg rule cards (`FLG_001`–`FLG_008`) describe the rule by its leg group, network, areas, time periods and product; the fare product cards (`FPD_001`–`FPD_005`, `FPD_007`) name the product by its name, code and price, and `FPD_007` counts the amounts with an example. These findings gain the row's fields as `details` keys (`FPD_007`: `example_amount`, `example_currency`); counts are unchanged.
- Planner cards for the timeframe rules (`TFR_001`–`TFR_008`) name the time period by its group, times and calendar, and an overlap names both ranges; planner cards for the rider category rules (`RCT_001`–`RCT_008`) name the category by its name, code and ages, and `RCT_006` names the fare products and the categories that would resolve them. Timeframe and rider category findings gain the row's fields as `details` keys (TFR_005: `service_id`, `previous_start`, `previous_end`, `start_time`); counts are unchanged.
- Planner cards for the fare transfer rules (`FTR_001`–`FTR_011`) describe the transfer by its two leg groups, fare product, time limit and transfer count as written, and show the value written. These findings gain the rule's fields as `details` keys; counts are unchanged.
- Planner cards for the service area rules (`LOC_001`–`LOC_004`, `LOC_006`–`LOC_011`) name the area by its name and code and its place in the list, and the attribution rules (`ATR_001`–`ATR_012`) name the organization and the operator, route or trip its row is attached to; the summaries count the records with an example organization. These findings gain `details` keys (`feature_id`, `area_name`, `organization_name`, `agency_id`, `route_id`, `trip_id`, `example_organization`); counts are unchanged. `LOC_005` and `LOC_012` concern the whole file and keep the general card.
- Planner cards for more cross-file and Flex rules (`XFL_014`, `XFL_015`, `XFL_019`, `XFL_022`–`XFL_025`, `XFL_027`, `XFL_031`, `XFL_033`, `XFL_034`) name the records behind the finding: the missing translated records and attribution targets, the routes with a network code, the stop or group on the other side of a group–stop row, the trip that uses an undefined zone, and the kind of record that shares a code. These findings gain `details` keys (`stop_id`, `location_group_id`, `trip_id`, `stop_sequence`, `clashes_with`, `route_count`, `example_routes`); counts are unchanged.

### Fixed

- A per-stop `STP_033` (stop without zone_id) finding reads as a sentence about that stop in French and Japanese instead of a summary of "1 stop(s)"; the per-stop finding gains `details.message_variant: stop`. Counts are unchanged.
- `DQ_018` deduplicates by file, row and field, like `DQ_019`. With deduplication by entity, all-caps `stop_headsign` rows (which carry no entity id) collapsed into one finding, and a route whose long name and description were both in capitals kept only one of them. These findings now appear one by one, so the DQ_018 count can rise.
- **Memory on fare_rules.txt with padded values.** An `FRL_002` (unknown route) that exists only because of whitespace is dropped in K7 when `fare_rules.txt` has a `DQ_016` root; K4 now makes the same decision and only counts it. mdb-992 padded every value and built 1.1 million `FRL_002` (1.2 GB) that were then dropped; the report is byte-identical (peak 3.7 GB → 2.5 GB).
- **Memory on feeds with an invalid `continuous_pickup` / `continuous_drop_off` column.** `STM_018` and `STM_019` kept every failing row until the end of the file. The list is now cut to the rows the feed summary shows (the first row of the 10 smallest trips) once it passes 4,096 rows, and the rest are counted. tfs-1014 (1.5 million rows per rule): peak 3.1 GB → 0.35 GB, report byte-identical.
- **Memory on feeds with a broken distance or sequence column.** `STM_056` and `STM_032` built a full notice for every failing row before folding them into one feed summary; on mdb-778 (22 MB zip) 2.25 million rows took 7.8 GB and 12 s. Notices are now built for the first 50 failing trips only and the rest are counted; the summary is identical (peak 8.1 GB → 1.0 GB).
- **Planner map: a trip without its own shape now follows its route's shape in the same direction.**
  `name_index.shape_routes` wrote the direction as `Gidiş`/`Dönüş`, while `trip_directions` holds `0`/`1`;
  the map compared the two, never found a match and drew straight lines between the stops. The
  direction is now `0`/`1` (empty when unknown). JSON consumers reading `shape_routes` see the new values.
- **`FRQ_006` message in English, French and Japanese.** The template added a unit to a value that
  already carries one (`20000s (333dk) min`); it now reads `headway 20000s (333 min) is too long (limit: ≤ 14400s)`.
- **Turkish text for the `JPN_033` remediation and the `AGN_015` message.** Both were shown in
  English to Turkish users.
- **`FIN_002`/`FIN_003` whitespace detection.** A `feed_publisher_url` or `feed_lang` padded with
  spaces is marked as whitespace-derived again (it briefly was not on `main`).

## [0.20.0] - 2026-11-13

Highlights. **Security:** hostile feeds can no longer make the engine work without bound, and a file the engine could not read to the end now returns `status: PARTIAL` (CLI exit code 1) instead of `COMPLETE`; a single very long value is capped at 4,096 characters per finding field; many stops at one coordinate no longer cost quadratic time; the web app refuses private-network URLs, ships a Content-Security-Policy and guards CSV exports; the ChatGPT plugin server adds a global rate limit and IPv6-embedded private address checks. Upgrade if you validate feeds you do not control. **Behaviour:** `STM_025` reports one finding per route, direction and stop pair (its count drops sharply; `details.segment_count` adds up to the old count), `STM_061` measures distance stop by stop, `FIN_019` no longer fires exactly at the window boundary, and `RTS_022` catches one-character short names at the start of the long name. **Output size:** planner cards add `details` fields to many findings, so full JSON reports carry more per finding; with `STM_025` aggregated, large reports still shrink (mdb-1220: 979 MiB → 158 MiB). For machine consumers of large feeds, `--compact-json` returns the scores, reports and per-rule counts without the finding list (mdb-2012: 35.9 MB → 43 KB).

- **Changed:** `STM_025` (stops under 10 seconds apart) reports one finding per route, direction and stop pair instead of one per trip. Detection is unchanged and nothing is dropped: `details.segment_count` adds up to the old finding count, `details.trips` (split into `trips_2`, `trips_3`… when long) lists every trip, `duration_min_seconds`/`duration_max_seconds` give the range and `example_trip_id` the shortest trip, whose rows the card shows. `entity_type` is now `Route` and `scope_key` the route_id. On large feeds the JSON report shrinks sharply: mdb-1220 979 MiB → 158 MiB (693,273 → 3,952 findings), run time 21.3 s → 17.5 s, peak memory 3.68 → 3.10 GiB; mdb-2012 35.9 MB → 16.4 MB. Finding counts for this rule drop accordingly; the rule is Info and does not affect scores.
- **Changed:** `RTS_022` (long route name repeats the short name) now also catches one-character short names when the long name opens with them followed by a space, `-`, `(` or `)` (`1 - Benidorm Intermodal`, `P (Pink Route)`), the form MobilityData checks. A single letter inside the long name still does not count. Finding counts rise on feeds that number their routes with one digit or letter.
- **Changed:** `FIN_019` (feed expires soon) no longer fires when `feed_end_date` is exactly the warning window away (7 days by default). The end date is inclusive, so such a feed still covers the whole window; MobilityData treats the boundary the same way. A feed ending today still fires.
- **Changed:** `STM_061` (impossible speed between distant stops) measures the distance stop by stop along the trip, as the sum of straight-line legs between consecutive stops, the same way MobilityData does. It used to take the straight line between the two endpoints, which undercounts on winding or out-and-back routes and missed trips that are impossible end to end. Finding counts can rise (mdb-1227: 9 → 12). The bus limit stays at 120 km/h.
- **Added:** planner cards for the booking rule rules name the rule and describe how it is set (real-time, same day or up to the day before; minimum and maximum notice; last booking and opening day and time) and show the value written. Booking rule row findings carry the row's `booking_type` and `prior_notice_*` values in `details`. Counts are unchanged.
- **Added:** planner cards for the fare definition rules name the fare by its code and price and show the value written. Fare definition row findings carry the row's `price` and `currency_type` in `details`. Counts are unchanged.
- **Added:** planner cards for the translation rules name the translation: which list and field, which record or text (by its name where the page knows it), the language and the translation written. A shared native/WASM step adds `details.table_name`, `field_name`, `language`, `record_id`, `record_sub_id`, `field_value` and `translation` to translation findings on a `translations.txt` row. Counts are unchanged.
- **Added:** planner cards for the feed info rules show the value written; the validity-date cards (`FIN_010`, `016`, `017`, `019`, `020`) give the window as written and the period the calendars actually run, so the planner can copy the dates. These findings carry `details.feed_start_date`, `feed_end_date`, `service_first`, `service_last` and the calendars setting each, as `CAL_020` does. Counts are unchanged.
- **Added:** planner cards for the calendar exception rules (`CLD_002`, `004`–`007`) name the calendar, say what is wrong with its special dates and, like the CAL cards, list the trips and routes that run on it; `CLD_001` names the row without a calendar by its date and kind. These CLD findings join the shared calendar-usage step (`trip_count`, `route_count`, `route_<i>_*`, `example_trip_id`) and `CLD_001` carries `details.date` and `exception_type`. Counts are unchanged.
- **Added:** planner cards for the fare rule rules name the rule by its fare (with price), route and zones, say which fare, route or zone is missing and in how many rules; `FRL_008` names the routes without a fare rule and `FRL_009` its example zone pairs by route. Fare rule findings carry the rule row's `route_id`, `origin_id`, `destination_id`, `contains_id` and its fare's `price` and `currency_type` in `details`; `FRL_009` adds `example_<i>_route_id`, `_origin_id`, `_destination_id`. Counts are unchanged.
- **Added:** planner cards for the agency rules name the agency and show the value written in the field the rule checks; `AGN_015` also offers the same address over https. Agency row findings carry `details.agency_name`, so an agency without a code (common when there is only one) is named instead of shown as unnamed. The planner field names now include email, fare information page and contactless payment support. Counts are unchanged.
- **Added:** the remaining transfer, frequency and pathway planner cards: the row checks `TRF_001`/`002`/`004`/`005` and `PTH_020`–`024` name what the row still says (the other stop, the trips, the kind of pathway), the feed summaries `TRF_005`, `FRQ_007`, `PTH_008`/`009`/`025`/`029` give their count and name their first examples, and `PTH_012`/`013`/`019` name the platforms, station or node. These row checks carry their row's values in `details`; the `TRF_005` and `FRQ_007` summaries keep their representative row's values, and the PTH summaries add `example_<i>_from_stop_id`, `_to_stop_id` and `_pathway_mode`. Counts are unchanged.
- **Added:** planner cards for the cross-file rules: `XFL_002` names the trip without stop times by route, direction and calendar and counts trips and routes, `XFL_012` gives the route's trip count, `XFL_013` the routes and departures of both directions sharing the shape, `XFL_006` the cancellation-only calendars, `XFL_020`/`021` the transfer's two stops. `XFL_002` carries `details.service_id`, `XFL_012` `trip_count` and `example_trip_id`, `XFL_020`/`021` the transfer context of the TRF rules. Counts are unchanged.
- **Added:** planner cards for the station pathway rules name the pathway by its kind (walkway, stairs, escalator, elevator…), its two ends and its station; `PTH_007` gives the time written and how many rows share it, `PTH_015` the speed it implies and how long the walk takes at the rule's 3 m/s, `PTH_002`/`003` the missing point. A shared native/WASM step adds `details.from_stop_id`, `to_stop_id`, `station_id` and the pathway row's mode, direction, length, time, stairs, slope and width to findings that name a pathway, after aggregation so the `PTH_007` summary gets them too. Counts are unchanged.
- **Added:** planner cards for the frequency rules (`FRQ_001`–`FRQ_012`) name the trip by route, direction and departure and give its period and headway as written; `FRQ_011` also says until when the previous period runs. Frequency findings carry `details.start_time`, `end_time`, `headway_secs` and `exact_times` from their row, `FRQ_011` also `overlap_until`; before, these were only in the Turkish message or not at all. Counts are unchanged.
- **Added:** planner cards for the transfer rules (`TRF_003`–`TRF_023`) name the stop riders leave and the stop they board, the time entered and the row; `TRF_020` also gives the distance, the walking speed it implies and how long the walk takes at the rule's 2 m/s, `TRF_012`/`016` the first of the repeated rows, `TRF_022`/`023` the two continuation trips, their calendars and the day both run. Transfer findings carry `details.from_stop_id`, `to_stop_id` and the row's trips, routes, type and time (before, the stops were only in the Turkish message); `TRF_020` adds `distance_m`, `TRF_012`/`016` `first_line`, `TRF_022`/`023` `trip_a`, `service_a`, `trip_b`, `service_b`, `conflict_day`. Counts are unchanged.
- **Added:** planner cards for the GTFS-JP dataset and profile rules (`JPN_006`, `022`–`027`, `031`, `033`) show the value written and the expected one, the agency, stop or routes concerned, and how many records; `JPN_006` tells its three cases apart. The planner field names now include stop type, feed start/end date and version, currency and route type. Counts are unchanged.
- **Added:** planner cards for the GTFS-JP agency, office and trip pattern rules (`JPN_002`, `003`, `005`, `011`–`018`, `020`, `032`) say which code, value and row is wrong and name the Japanese lists in planner words. `JPN_014`/`015`/`017` carry `details.issue` (empty, duplicate, undefined) and, for a duplicate, `details.first_line`; before, the first row was only in the Turkish message. Counts are unchanged.
- **Added:** planner cards for the GTFS-JP kana rules name the Japanese text that lacks a reading (stop, route number or long name, headsign, agency) and count distinct names, since one reading covers every record spelled the same way. `JPN_019`/`JPN_021` (invalid or empty/conflicting kana row) carry what the row translates (`details.table_name`, `field_name`, `record_id`, `record_sub_id`, `field_value`, `issue`; `other_line` for a conflict); `JPN_028`–`JPN_030` show their source text and affected record count. Counts are unchanged.
- **Added:** the file summaries of `ARC_032` (HTML markup), `ARC_033` (unescaped quote) and `ARC_037` (non-ASCII ID) carry `details.affected_rows` and their first example (`example_field`, `example_value`; `ARC_032` also `example_markup`, `ARC_033` `issue`); before, the row count was only inside the Turkish message. `ARC_030` (tab or line break) names the column and shows the value like `ARC_021`. The planner view shows these, the row count of `ARC_022`, and names the list and column of `ARC_025`/`ARC_035` in planner words.
- **Added:** `ARC_021` (problematic character) names the column (`details.field_name`) and shows the value around the character, the character written as `⟨U+XXXX⟩` (`details.value_excerpt`). The planner view shows the affected and example rows for `ARC_012` (and tells valid trailing-field omissions apart), the header column for `ARC_014`/`ARC_015`/`ARC_017`, and which recommended file `ARC_020` misses.
- **Added:** `ARC_002`/`ARC_003` (file is not UTF-8) now say where the first unreadable byte is: `details.invalid_line`, `invalid_byte_offset` (from the file start, BOM included), `invalid_bytes` (hex) and `text_before` (the readable text just before it on that line). The planner view lists file-level ARC findings by the planner's name for the list, shows `ARC_011` sizes in KB/MB, and `ARC_008` now says that both calendar files are missing (it said one was).
- **Changed:** invalid UTF-8 later in a streamed file (`stop_times.txt`, `shapes.txt`, `trips.txt`, `calendar_dates.txt`) is now reported like in any other file: `ARC_002` (plus `ARC_003` for an optional file, `details.invalid_line` = record number) and the file is listed in `partial.unavailable_files`. Before, only the first bytes were checked and later invalid bytes were silently turned into U+FFFD. Feeds with such bytes now return `PARTIAL` instead of `COMPLETE`.
- **Security (web app):** loading a feed by URL refuses local, private and link-local addresses (`localhost`, `192.168.x.x`, `10.x.x.x`, `[::1]`, …), and a redirect that ends on such an address or off https is refused before its body is read.
- **Security (ChatGPT plugin server):** a per-instance limit (`GTFS_GLOBAL_RATE_LIMIT`, default 60 analyses per `GTFS_GLOBAL_RATE_WINDOW_SECONDS`, default 60) counts every analysis whatever `openai/subject` the caller sends; changing the subject on every call bypassed the per-subject limit.
- **Security (behaviour change for CLI/SDK consumers):** hostile feeds can no longer make the engine work without bound, and a file the engine could not read to the end is no longer reported as checked. Such runs now return `status: PARTIAL` (CLI exit code 1) where they used to return `COMPLETE`:
  - the second read of the streamed files (`stop_times.txt`, `shapes.txt`, `trips.txt`, `calendar_dates.txt`) uses the same size and compression-ratio limits as the first read (12 GiB per file, 16 GiB per feed). A stream cut by a limit or a corrupt ZIP entry used to end silently as if the file were complete; it is now named in `partial.root_structural_errors` ("could not be read to the end").
  - CSV files read into memory share a budget of 50 million cells per feed. A file over it is not checked at all (a cut copy would report false missing references), is listed in `partial.unavailable_files` and named in `partial.root_structural_errors`.
  - the `LOC_011` polygon checks in `locations.geojson` share a budget of 250 million point pairs per file (one polygon of up to about 15,800 points fits). A polygon over it is not checked, and `partial.skipped_checks` lists `K1::LOC_011`.

  Real feeds should not reach these limits: the large tables are streamed and not counted against the cell budget. This has not yet been confirmed on a corpus run.
- **Security:** `ARC_017` (unknown column) lists at most 100 unknown columns per file, then one summary finding for the rest (`message_variant: truncated`, `observed_value` = the number of columns not listed). A header with 200,000 junk columns produced about 200,000 findings and 119 MB of JSON. The largest real count in the latest corpus run is 81 per feed, so counts for real feeds are unchanged.
- **Security:** many stops at one coordinate no longer take quadratic time and memory. `STP_016`/`STP_017` emitted one notice per stop PAIR before deduplication kept one per stop, so 10,000 stops at one point took over 90 seconds and 7.6 GB; each stop now emits only the notice deduplication would keep (0.1 seconds, 95 MB). Findings and output are unchanged.
- **Security (ChatGPT plugin server):** URLs whose IPv6 address embeds a private IPv4 (IPv4-mapped, NAT64, 6to4, Teredo) are rejected regardless of the Python version, and the analyzer output read into memory is capped (`GTFS_MAX_OUTPUT_BYTES`, default 32 MB).
- **Security:** a single very long CSV value no longer inflates the output. The engine copied feed values verbatim into every finding that names them (`entity_id`, `scope_key`, `observed_value`, the message, `details`…), so one 8 MB field in a 9 KB ZIP made the full `--json` output 654 MB. Every feed-derived text field of a finding is now cut at 4,096 characters and ends with `… (+N B)` (N = the bytes removed). Rule titles and remediations are not affected. Output for values up to 4,096 characters is unchanged; the longest real value seen in corpus samples is about 300 characters.
- **Security:** CSV exports now also keep cells starting with a tab or carriage return as text (formula injection), and the compare page's CSV uses the same guard (it had none).
- **Security:** the web app's production build carries a Content-Security-Policy (no inline scripts or event handlers), and planner calendar titles and map labels escape feed values.

- **Changed:** rule titles are now written in English in the engine; Turkish titles come from the Turkish dictionary like the other languages (first step of #201). English, Japanese and French output is unchanged. With `--lang tr` and in the Turkish `RULES.md`, 74 titles now match the shorter titles the Turkish web interface already showed (for example `AGN_015` "agency_url güvensiz http (https önerilir)"). The English and Japanese `RULES` files no longer show a stray backslash in the `LOC_008` title.
- **Changed:** `CAL_008` (a service ends within the expiry warning window, was `HIGH`) and the partial wheelchair rules `STP_037` and `TRP_028` (some stops or trips lack wheelchair information, were `MEDIUM`) are now `INFO` and no longer lower the score. `CAL_008` depends on the run date rather than the feed; the wheelchair fields are optional, and a feed that filled them for some stops or trips was scored lower than one that filled none. All five wheelchair rules are now `INFO`. Findings are still reported; counts are unchanged. A run with `--fail-on high` or `medium` no longer fails on these findings.
- The npm SDK package check now allows up to 8 MB unpacked (was 7 MB).
- **Changed:** six project-specific threshold rules are now `INFO` and no longer lower the quality score: `CLD_005` (date year outside 2000–2099, was `CRITICAL`), `FIN_020` (feed window under 7 days, was `MEDIUM`), `LOC_006` (Flex area over 500 km², was `MEDIUM`), `CAL_020` (feed window over 5 years), `RTS_011` and `STP_019` (names over 100 characters), all previously `LOW`. Their thresholds have no basis in the GTFS reference or the MobilityData validator. Findings are still reported; counts are unchanged. A run with `--fail-on critical` (or `medium`, `low`) no longer fails on these findings.
- Add planner evidence to the location cards `GEO_002`–`GEO_022`, completing the location group: a far-off stop is shown with the network's middle and, when latitude and longitude look swapped or a sign flipped, the likely position; a stop at 0,0, rounded to whole degrees or near the pole by the stretch between its neighbours on its trip; a stop off its line with the line's nearest point; a cluster with its stops and distances; a long stretch of a drawing with its two points; a drawing's 0,0 point left out of the line with the rows around it; a drawing whose points coincide by that one place; the network's extent and its farthest stops; all stops in a tiny area ringed; the most crowded shared positions with their stops. The engine adds the stop and drawing context, the stretch's two points (`GEO_006`/`007`), the cluster's stops (`GEO_012`), the extent and the truly far stops (`GEO_013`/`014`, without 0,0 placeholders), the 0,0 point's count and order (`GEO_017`), the area's stops (`GEO_018`), the coinciding points (`GEO_020`) and the shared positions (`GEO_021`). Counts are unchanged.
- Leave a drawing's 0,0 points out of every planner map line, so a shape with a placeholder point no longer runs out to the ocean on the cards of its trips and routes.
- Draw planner maps on the feed's real lines instead of straight between stops: other trips and routes on a card (`TRP_022`, `STP_016`/`017`/`020`/`039`, `VAT_005`/`008`) use their drawings, a trip without its own drawing uses its route's line in the same direction, red stretches between stops follow the line, and large feeds now fetch every drawing a map uses, not only the selected trip's. Straight lines remain only where the feed has no drawing for that route and direction.
- Show the route's number instead of its record code under "Route code" in a planner card's technical details, as everywhere else on the page.
- Add planner evidence to the route cards `RTS_024`–`RTS_031`, completing the route group: invalid contactless and sort-order values are explained; a route without an agency offers the feed's one agency; routes sharing a number or a long name are listed with their numbers, names and trips, each drawn in its colour; continuous pickup or drop-off on a route with on-demand trips names the trip; an extended vehicle type is named with its nearest basic type; a code-less row is named by what it carries. The engine adds the agency (`RTS_025`), the on-demand trip (`RTS_028`), the row's number and name (`RTS_031`), the trip context for these findings and, per route, the trips of a group (`RTS_026`/`027`). Counts are unchanged.
- Add planner evidence to the route cards `RTS_012`–`RTS_023`: a route without trips names any record with the same number that has them (and draws its trip); invalid continuous pickup and drop-off values are explained; a route with no service days lists its calendars; a route without shapes shows its straight lines; routes sharing a name are listed with their trips and each drawn in its colour; a route address equal to the agency's, a number too long for Google, a long name repeating the number (with a cleaned name offered) and a description repeating a name say so with the value. The engine adds the same-number routes (`RTS_012`), the calendars (`RTS_016`), the name (`RTS_021`), the trip context for these findings and, per route, the trips of a group sharing a name (`RTS_019`). Counts are unchanged.
- Add planner evidence to the route cards `RTS_001`–`RTS_011`: each card names the route by its number, says how many trips it has and draws its lines in its colour with an example trip's numbered stops. A repeated route code shows what both rows say (number, name, vehicle type); a missing agency lists the agencies defined; a route without a name offers one from its first and last stops; an invalid vehicle type lists the valid types by name; invalid addresses and colours show the value written; a low-contrast badge is previewed as it is and with a readable text colour; overlong numbers and names show the text. The engine adds these details and, in a shared native/WASM step, the route's trip count and an example trip. The planner cards' "what to do" steps no longer split at abbreviations such as "e.g.". Counts are unchanged.
- Add planner evidence to the shape cards `SHP_024`–`SHP_030`, completing the shape group: a stop whose written distance points elsewhere on the line pins that place next to the stop (linked in red, the stop red in its trip); a trip whose distances exceed the shape's names both largest values and flags a likely metre/kilometre mix-up; an overdetailed shape names its point count against the limit; consecutive points sharing a distance pin both and give how far apart they are (a decimal under 10 m); a shape missing distances that trips rely on names how many points lack them and lists the trips. The engine adds the shape, trip, written distance and pointed place (`SHP_024`), both largest distances (`SHP_025`), the point count and limit (`SHP_026`), both points with their distance and gap (`SHP_028`/`029`) and the shape's routes and example trip for these findings. Counts are unchanged.
- Add planner evidence to the shape cards `SHP_014`–`SHP_023`, naming the shape by its route numbers and drawing it in the route's colour with an example trip's stops: a line end far from the first or last stop pins the line's start or end and the stop, linked in red; a sparse shape names its length and points and pins them; a shape drawn backwards names the first stop; a trip whose stop order conflicts with the shape names the trip and the stop (red in its stop list); an unused shape gives its points and length; a shape whose trips have no stop times lists those trips; a repeated point names its two positions in the order and circles the place; a negative or unreadable distance names the row; a stop near several parts of a line names how many; a repeated point with the same distance names it. The engine adds the shape's routes and example trip for these findings (also when the finding is about a trip or stop, via `shape_id`), the point count and length (`SHP_015`), the trips without stop times (`SHP_019`), the repeated point and its positions (`SHP_020`, `SHP_023`), the rows around a point (`SHP_021`) and the parts and trip (`SHP_022`). Counts are unchanged.
- Add planner evidence to the shape cards `SHP_001`–`SHP_012`: each card names the shape by the route numbers drawn with it ("S8's shape „SA“"), lists an example trip stop by stop and draws the shape in the route's colour with that trip's stops. The faulty spot is red: a point without a valid position is shown by the stretch between the rows before and after it (circled); a code-less point is pinned and named after the shape of the rows around it; an invalid order number, a single-point shape and a repeated point are pinned by row; a repeated order number pins both rows with their distance; a distance going backwards shows the order, both distances and the stretch going back; a self-crossing is circled at the crossing; stops far from the shape are red and listed with their distance to the line. The engine adds the shape's routes, trips and example trip for these findings (per example for the summaries) in a shared native/WASM step, the neighbouring rows of a point row, the first row of a repeated order number, the decreasing point (`SHP_005`, per example in the summary), the single point (`SHP_006`), the crossing (`SHP_009`), the repeated point (`SHP_010`) and the far stops' distances (`SHP_012`). Counts are unchanged.
- Add planner evidence to the stop cards `STP_033`–`STP_045`, completing the stop group: a stop without a fare zone names the zones of the stops before and after it on its trip (the summary how many stops do have a zone); a stop address equal to the agency's or a route's names the route and lists and pins the stops sharing it; a station attached to another record and a platform whose name lacks its station's name link the two (the station's name offered in the platform name); missing wheelchair information names the busiest stops without it; a repeated stop number names both stops, their distance and their trips (both in view, linked); generic words in names and platform codes are shown with the cleaned value offered; invalid addresses show what is written per stop; access values out of place say why (the record's type or no station); platform codes without a station name each stop's nearest station. The engine adds this context (`STP_033`/`035`/`036`/`037`/`038`/`039`/`041`/`042`/`043`/`045`) and the stop context for `STP_033`/`036`/`039`/`040`/`041`/`044`. Counts are unchanged.
- Add planner evidence to the stop cards `STP_021`–`STP_032`: a boarding area attached to a non-platform names that record and its type (linked on the map); missing and overlong stop numbers, spoken names with markup, invalid street-access values and descriptions repeating the name name the stop, the value and the trips using the stop; a stop far from its station names the distance, the limit and a nearer station within 1 km (all three pinned and linked, listed in a table); a station without platforms names the stops around it that belong to no station (its likely platforms, linked); platforms joined by walkways but outside any station name each platform's nearest station. The engine adds this context: the parent and its type (`STP_021`), the code (`STP_028`), a nearer station (`STP_029`), the nearby station-less stops (`STP_030`), each example platform's nearest station (`STP_032`) and the stop context (trips, routes, neighbouring stops) for `STP_022`–`026`/`028`/`029`/`031`. Counts are unchanged.
- Add planner evidence to the stop cards `STP_011`–`STP_020`: an entrance, node or boarding area without a station names its type and the nearest station (pinned and linked); a station used by trips names the trips and the station's platforms they should call at; invalid wheelchair values, unknown timezones (with the dataset's own timezone offered), unknown levels (with the defined levels listed) and overlong names name the stop and where trips use it; stops at the same point or too close name both stops, their distance and the trips and routes at each (both pinned, each with its own trip, linked); a stop no trip calls at names the nearest stop trips do use within 150 m with its trips (often the record used instead), drawing that stop's trip. The engine adds this context: the type and nearest station (`STP_011`), the station's platforms (`STP_012`), the dataset's timezone (`STP_014`), the defined levels (`STP_015`), the other stop and distance (`STP_016`/`017`), the nearest used stop (`STP_020`), and the stop context (trips, routes, neighbouring stops) for `STP_012`–`017`/`019` and the second stop of `STP_016`/`017`/`020`. Counts are unchanged.
- Add planner evidence to the stop cards `STP_001`–`STP_010`: each card names the stop and says where trips use it ("12 trips call at this stop (S8); for example the 06:00 trip … calls here between Çarşı and Liman"), listing that trip stop by stop with the stop in red. A repeated stop code shows both rows' names and positions (both pinned, with the distance), a code-less row its name, number and position, a missing station the nearest station within 1 km (pinned and linked), a parent that is not a station its type by name, an invalid type the likely one when trips call at it. Stops without a usable position (`STP_003`–`STP_007`) are shown on the map by the stretch between the stops before and after them (red, circled) when both have a position; the `STP_004`/`STP_005` summaries open into their stops, each with its own trip. The engine adds the trips, routes and neighbouring stops of each stop finding in the shared native/WASM step (`STP_001`/`003`/`006`/`007`/`008`/`009`/`010`, per example stop for `STP_004`/`005`), both rows for `STP_001`, the row's name, code and position for `STP_002`, the nearest station for `STP_009` and the parent for `STP_010`. Counts are unchanged.
- Add planner evidence to the network analysis cards `VAT_001`–`VAT_008`: near-duplicate routes (the shared stops and the stops only one route serves, both routes drawn), stops where a transfer is missing (the nearby stop a transfer could link, its distance and routes, both stops linked on the map, the action naming both stops), trips whose duration stands out (its duration against the same path's trips at that time, listed by departure), groups of stops cut off from the network (each group's routes, example trip and the nearest main-network stop with its distance, linked on the map), one route carrying most trips (the trip share per route) and one shape on many routes (the routes on it, each drawn along its own stops). The engine adds the context these need (`VAT_001`/`002`/`003`/`005`/`006`/`007`/`008`); `VAT_002`/`007` now pick the nearest qualifying stop, with the same outcome. Counts are unchanged.
- Add planner evidence to the remaining trip cards `TRP_017`–`TRP_035`: frequency trips without stop times (with their window), continuous service without a route shape, headsigns that name an intermediate stop (red in the stop list, the real last stop named), missing bicycle and wheelchair information (counts and the trips), overlapping trips in one vehicle block (both trips' times, both on the map), no service in the next 7 days (the next service day and the trips affected), mixed route types in a block (by mode name), trips on calendars with no service day, empty route or calendar codes (the row's trip named), invalid car and safe-duration values. The engine adds the context these need (`TRP_017`/`020`/`021`/`022`/`023`/`025`/`028`/`029`/`031`/`035`) and calendar usage for `TRP_023`/`026`. Counts are unchanged.
- Name trips the way planners know them on every planner card: route number, headsign and first departure ("S8 · Liman yönü · 06:00" in tables and on the map line, "S8 hattının „Liman“ yönündeki 06:00 kalkışlı seferi" in sentences) instead of `trip_id`, which now shows only where the code itself is the finding and in the technical details. Converts the DQ, CAL, OPR and STM_050 trip columns and texts. Add planner evidence to the trip cards `TRP_001`–`TRP_015` (repeated and empty trip codes with their rows, missing routes, calendars and shapes, invalid direction, wheelchair and bicycle values, missing headsigns with the last stop offered, trips without a direction on two-way routes, single-trip routes, long trip numbers, blocks that join no trips), drawing the trip in question with numbered stops. The engine adds `first_line` and the code-less row's route, calendar and headsign (`TRP_001`), `example_values` (`TRP_005`), `example_trips` (`TRP_012`), `example_trip_id` (`TRP_013`), `trip_short_name` (`TRP_014`) and block examples (`TRP_015`). Counts are unchanged.
- Add planner evidence to the operational cards `OPR_001`–`OPR_025`: each card names the route, direction, calendar, times and trips in the planner's words (the two departures around a long gap or a close pair, weekday-only routes, unusual headways against similar routes, one-stop, looping, too-fast and too-short trips, night trips, mixed accessibility or bicycle answers, calendars that never run or pause, one-way routes, shared shapes, the longest transfers, calendar overlaps and special-day conflicts with their dates, very busy calendars and very short trips). Cards add tables (the departures, the yes/no trips, the transfers, the shortest trips, the dates, the route's calendars), draw the trip in question with numbered stops (route cards their example trip), pin the transfer stops, and show direction, calendar and the faulty spot on route rows. The engine adds the context these need (`OPR_001`/`003`/`004`/`005`/`009`/`010`/`012`/`014`/`025`) and calendar usage for `OPR_011`/`012`/`016`. The calendar usage sentence now says the trips *use* the calendar (it read "run" also for calendars that never run). Counts are unchanged.
- Add planner evidence to the remaining calendar cards `CAL_014`–`CAL_025`: the calendar's days against the dataset's validity period, the first service day and days until it (also the expected GTFS-JP case), the calendars running more than two years ahead, the not-yet-started and never-running calendars, the dataset's validity window and its length next to the period the calendars really run (with the calendars setting each end and a suggested window), the next service day after a pause, the empty calendar code's row, the placeholder end date and the empty weekday. Calendar cards name and map the trips and routes on their calendar as for `CAL_001`–`CAL_013`. The engine adds `first_service_date`/`days_until` (`CAL_015`), the far calendars (`CAL_016`), the window and the calendars' real period (`CAL_020`) and `next_active` (`CAL_021`, `CAL_024`). Counts are unchanged.
- Add planner evidence to the calendar cards `CAL_001`–`CAL_013`: each card says in the planner's words what is wrong with the calendar (the repeated code and its rows, the weekday and value, the unreadable or reversed dates, no weekday with or without exception dates, the gap dates, the end date and days left, the active days) and how many trips on how many routes run on it. The card lists the calendars of a summary with their days and validity, the routes on them (most trips first) and an example trip stop by stop; the map draws that trip and the other routes' lines in their colours. The engine adds the trips and routes per calendar finding (`trip_count`, `route_count`, `route_<i>_*`, `example_trip_id`) plus `first_line` (`CAL_001`), `days_left` and the full calendar list (`CAL_008`), `last_end_date` (`CAL_009`) and the active days (`CAL_010`). Counts are unchanged.
- `DQ_016` speaks of the list ("Stop list") and its columns ("Stop name") instead of file and column names, says when the spaces sit in code fields and so break links to other lists, and labels its record with the list name. Columns without a planner name keep their own. Each sample now also carries its row (`sample_<i>_line`) and the record it sits on (`sample_<i>_record`, the file's key column named in `record_field`), so the card names that stop, route or trip and maps it (stops pinned red, a route's or trip's line drawn). Counts are unchanged.
- Data-quality planner cards name what they are about and draw the trip behind it: `DQ_003`/`DQ_004` name the route, `DQ_018`/`DQ_019` say which name it is (stop name, route long name or description, trip or stop headsign) with its value and add a name-type column to the list, `DQ_021` describes repeats in the planner's words per kind of record (stop, route or trip codes, calendar dates, fare rules…) with the action that fits and lists each repeated code with its name and row numbers. Route records, headsign rows and the `DQ_006`/`DQ_013`/`DQ_020` summaries map one example trip with numbered stops and list its stops in order; `DQ_020` keeps the whole trip in view. Groups that mix routes, stops and rows count records. Counts are unchanged.
- Add planner evidence to the data-quality cards `DQ_012`–`DQ_022`: `DQ_012` lists the agencies, `DQ_013` the trips (mapped), `DQ_016` one raw value per column with its spaces made visible, `DQ_017` the stops near (0, 0) with their written position, `DQ_018`/`DQ_019` the trip and stop behind a `stop_headsign` row (mapped), `DQ_020` the routes with the most trips without a headsign and an example trip whose last stop is offered as a headsign, `DQ_021` each repeated key with the file lines that carry it (repeated stops, trips and routes mapped), and `DQ_022` the shared stop name and the stops carrying it (pinned). Counts are unchanged.
- Add planner evidence to the data-quality cards `DQ_005`–`DQ_011`: `DQ_005` names the calendar count and the last day any calendar runs, `DQ_005b`/`DQ_009` the trip count and first trips, `DQ_005c` the first stops without a position with their type and parent station, `DQ_006` the routes with the most trips without a shape and an example trip (drawn on the map the way apps show it, straight between stops), `DQ_010` the agencies the routes do use, and `DQ_011` the one stop (pinned on the map). `DQ_003`/`DQ_004` on a route without a shape now map its first trip's stops instead of the whole network. Counts are unchanged.
- Add planner evidence to the `STM_050` feed summary: how many rows with an empty timepoint carry a time, the file's row count, and the first 50 such rows in file order with trip, stop, sequence and times. The card names the counts and gives one fix per kind (`timepoint=0` for rows without a time, the planner's call for rows with one), lists the rows, and maps the first row's trip with its rows in red. It stays one finding.
- Add planner evidence to `STM_058`–`STM_061`: the on-demand row's zone or stop with its unreadable window time; the stop row set to book by phone with both sides' settings; for two overlapping on-demand records each zone's sequence, window, offered sides and outer ring, the side both offer and the overlapping time; and for a distant stop pair the stop sequences, the route type's limit and the fastest trip's departure, arrival and stops between. The cards name them and list them in a table; the `STM_060` map outlines both zones in red, and the `STM_061` map draws the fastest trip with the pair's stops in red and their sequences. The counts of findings are unchanged.
- Add planner evidence to `STM_051`–`STM_055`: for the on-demand rows with a fixed pickup, drop-off or continuous setting, the zone or stop, its window and the value written (an empty cell is shown as counted as 0), and for `STM_053` the example trip's stops sharing one time with one row either side (up to 50, in stop order); its fix names those stops and the window to spread their times in, up to the next stop's time, and says no change is needed when the stops really are that close. The cards name them and list them in a table; the route map draws the example trip with the repeated-time stops in red, and the on-demand maps draw the trip's route with a stop-based row's stop in red (zone shapes are not drawn). The counts of findings are unchanged.
- Show planners the previous, faulty and next stop time behind `STM_003`, `STM_004`, `STM_045`, `STM_048` and `STM_049`, with stop sequence, arrival and departure as written in the feed; for `STM_048`/`STM_049` the faulty time also shows the value it should have (`00:10 → 24:10`). The `STM_045` card names the service-day end the engine used (27:00 by default, or the configured or rail window) instead of always saying 27:00. The `STM_048`/`STM_049` rule cards now describe the observed value as the time written on the row. The counts of findings are unchanged.
- Add planner evidence to `STM_041`–`STM_047`: the stop and zone written on the same row, the stop and headsign text with the unsupported character, a long trip's two ends with how many distinct stops it visits, the stop and times of a stop time without a trip, and for a trip's exact timepoints without a time the stops, sequences and missing side (up to 50, in stop order). The cards name them, list them in a table and mark them on the route map; the feed-size card names the row count. The counts of findings are unchanged.
- Fix the `STM_056` planner map marking the wrong step: the distance fails to grow from the previous stop to the faulty one, but only the faulty stop was red and the next section was drawn in orange, so when the two stops sit on almost one point the map highlighted the step after the error. Both stops of the faulty step are now red, the step is drawn along the route line and circled, the caption names it by stop sequence, and the orange next section is gone. Card maps gain a dashed highlight circle option. A stop name ending in a full stop no longer doubles it in the stop order.
- Fix `STM_017` flagging on-demand zone rows: stop_times rows with a `location_id` or `location_group_id` and no `stop_id` have no point on the shape and must not carry a distance (MobilityData `forbidden_shape_dist_traveled`), yet they were counted as missing. Only rows with a stop now count (mdb-2447: 73 false findings → 0, no other rule changed). The planner card no longer asks to remove other distances when every stop of the trip lacks one.
- Tell planners which case each `STM_036` trip has and where: the feed summary now counts trips whose stop sequence goes backwards and trips whose rows are spread over the file, and lists up to 50 trips with the stops involved or the file lines. The `STM_017` stop table header now says "cumulative distance", and the on-demand (`STM_037`–`STM_040`) tables show only the columns each finding is about, so they no longer push past the card.
- Report `STM_035` once per route and stop instead of once per trip: a stop repeated twice in a row is written in a route's stop pattern and repeated on every trip of it (corpus: 593,671 findings). The finding names how many trips of the route have it and lists up to 50 with service days and validity range. The planner maps of `STM_032`–`STM_035` now draw the route direction with the faulty stop in red, and a map pin no longer loses its stop sequence when the same stop is marked again later.
- Add planner evidence to `STM_032`–`STM_035` and the on-demand rules `STM_037`–`STM_040`: the two rows sharing a stop sequence, a trip's only stop, the stop with only one time, the repeated stop's segment, and for on-demand rows the zone, its window, the booking rules and the fixed time written next to the window. The cards name them and list them in a table; the counts of findings are unchanged.
- Make the "Details and Fix" filters behave like the planner page: the rule and file lists show how many findings each option would show under the other filters, and a chosen option whose findings are all filtered out stays selected with (0) instead of silently falling back to "All".
- Link the planner page filters: every option list (rule, file, route, stop, shape, service) now offers only what is still reachable under the other active filters, with the number of records it would show, and keeps a chosen option even when its count drops to zero. Picking a route narrows the stop list to that route's stops, and so on. Route/stop/shape/service filters now search every row of a card, not only the first 500 shown.
- Name a reversed route line as the cause on the `STM_056` planner card: when the engine reports `SHP_016` for the trip's shape, the card says the line is drawn backwards and asks to fix its direction first. In one measured export every trip with a constant distance had a reversed line.
- Tell planners when a whole `STM_056` trip carries one distance: the finding marks a trip whose every stop has the same cumulative distance (`trip_constant_value`, `trip_stop_count`) and the summary counts such trips (`constant_trips`); the card then describes the trip and points at the export setting. The card no longer shows a dash for a missing neighbour stop and drops the "not the straight-line distance" sentence. The number of findings is unchanged.
- Add planner evidence to `STM_028`, `STM_029`, and `STM_030`: the longest step between timed stops for a too-long trip (where a day often rolled over by mistake), the stop count and straight-line distance between the end stops for a too-short trip, and the stop with its neighbours' cumulative distances for an invalid distance. The cards name the stops and measures, list them in a table, and map the trip with its route direction; the `STM_030` card now says "cumulative distance" and covers non-numeric values. The number of findings is unchanged.
- Add the segment's stops (sequence, times, previous and next stop) to `STM_025` and `STM_026` findings, with the planned duration and straight-line distance (`STM_025`) or the straight-line distance and the applied threshold (`STM_026`); the planner cards name the two stops and the measured value and list the stops in a table. The number of findings is unchanged.
- Report `STM_021` once per stop pair instead of once per trip: the problem is two stops in `stops.txt` sharing one coordinate, and one pair used to repeat on every trip that runs between them (mdb-853: 18 identical-looking rows, monthly copies of the same trips in both directions). The finding names how many trips use the pair and lists up to 50 of them; the planner card shows them with stop order, service days, and the calendar's validity range.
- Fix `STM_024` keeping only one of several unit-mismatch findings per feed: with no line number, row-level deduplication collapsed them. One flagged shape is still a trip finding; several now give one feed summary with up to 50 shape examples. Each finding carries the drawn shape length in metres, so the planner card can show which of the two cumulative distances uses another unit; the card compares both with the map length in a table and marks the last stop on the map.
- Add up to 50 row examples (one per trip before a second row from the same trip) with the stop, stop sequence, and times, and the distribution of the written invalid values, to the `STM_022` feed summary; the planner card lists the rows, names the stop and the written value, and marks the stop on the map. The number of `STM_022` findings is unchanged.
- Show the two `STM_021` stops at the same place in a planner stop table with stop sequence, coordinates, and distance from the previous stop, together with the previous and next stops; the map draws one red pin naming both stops. The engine adds the stop sequences, times, and neighbouring stops to the finding.
- Add row context to `STM_056` findings (the failing stop with the two stops before and after it: stop sequence, times, and distance along the shape). Above 50 findings `STM_056` stays one feed summary, which now carries up to 50 row examples (`example_<i>_*`, one per trip before a second from the same trip); the planner card lists them as rows.
- Add stop-time, distance, service, and focused route-section evidence to the `STM_020` planner card.
- Add the affected route section, stop times, service context, and focused real geometry to the `STM_018` planner card.
- Match the `STM_019` planner card to `STM_018` with route-section evidence, stop times, service context, and focused real geometry.
- Split the `STM_017` planner card into feed-summary and trip evidence, with affected trip examples, missing-stop tables, service context, and focused maps.
- Add the first stop's next two actual stops and their times to the `STM_015` planner card.
- Add the last stop's previous two actual stops and their times to the `STM_016` planner card.
- Show the selected real trip geometry and all of its stops on `STM_014`, and keep a route-direction shape visible for one-stop `STM_015` trips.

## [0.19.0] - 2026-11-03

- Add a plain-language planner `card` (`title`, `what`, `action`) to every `--compact-json` R9 item and `rules --json` row, in the `--lang` language. Cards are exported from the UI's `producer.card.<RULE>.*` keys into `crates/core/locales/*.json`, Turkish included. `what` is left out when the card text needs per-finding values.
- Add Spanish (`--lang es`) as a cards-only language: 619 planner cards; titles, messages and remediations fall back to English. The web UI does not offer it.

## [0.18.0] - 2026-11-03

- Add the missing stop's adjacent stops, arrival/departure times, and trip service context to STM_006 planner cards.
- Add the affected stop and pickup-type definitions to STM_009 planner cards.
- Add the affected stop and drop-off-type definitions to STM_010 planner cards.
- Add neighboring stop times, segment distance in meters, and speed to STM_012 planner cards.
- Add the direction, sample departure and service days, neighboring stop times, segment distance, and speed to STM_014 planner cards; remove the duplicate route-code column.

### Added

- **Richer compact/catalog JSON.** R9 items now carry rule severity, class, message and
  remediation metadata; `validate --compact-json --samples N` can add the first N root-cause
  records per R9 rule, and `rules --json` exposes the same message/remediation templates.

- **`validate --max-notices-per-rule N`.** Keeps at most N notices per rule in
  the `--json` output, like the web UI does with 500, and reports the real
  count of each truncated rule in `capped_totals`. Scores, the publish verdict
  and the R9 queue are computed before truncation, so they match the full
  output. On a 13 MB feed with 840,578 notices the JSON drops from 848 MB to
  0.8 MB with N=20. Peak memory is unchanged.

- **`gtfs-sdk` validates large feeds.** The package now ships a wasm64 engine
  next to the wasm32 one and picks it where the runtime supports Memory64
  (Node.js 24+, current Chrome/Firefox). Feeds that failed with
  `ResourceLimit` on wasm32 (36–60 million `stop_times` rows, ZIPs up to
  1.28 GB) now complete; results are identical on both engines. The input
  limit follows the engine: 512 MiB on wasm32, 2 GiB on wasm64.
  `GTFS_SDK_ENGINE` pins one engine in Node.js. The package grows to about
  2.0 MB packed. When a feed runs the wasm32 engine out of memory, the
  `ResourceLimit` error's `detail` now says so and points to Node.js 24+
  instead of only `unreachable`.
- **"For Planners" tab (beta) in the web UI.** Findings are grouped by the
  part of the timetable a planner edits (trip times, stops, service days,
  shapes, routes, fares, agency) and told in plain language in tr, en, fr
  and ja: what happened, where, and what to do. Each topic has a map with
  route-coloured shapes and direction arrows, an affected-records table
  (10 rows first, up to 500), and agency, route, stop, shape and service
  filters. The base map uses OpenStreetMap tiles.
- **More structured evidence on notices.** `STM_012` details add
  `stop_sequence_a/b`, `distance_km`, `scheduled_gap_seconds`,
  `distance_method`, and `speed_kmh` or `speed_lower_bound_kmh`
  (`intermediate_stop_count` when untimed stops were skipped). `STM_015` and
  `STM_016` add `stop_id`, `departure`, `stop_count`, `timed_stops` and the
  nearest timed neighbour (`next_*` / `prev_*`). `STM_008` adds the stop
  before the departure row and after the arrival row with their times.
  `STM_028` and `STM_029` add the first and last stop with their times
  (`first_stop_id`, `first_departure`, `last_stop_id`, `last_arrival`),
  `STM_045` the `stop_id` of the late departure, and `STM_021` the
  `stop_a`/`stop_b` pair its rule card already described. `STM_003` and
  `STM_004` (unparseable arrival/departure time) add the row's `stop_id` and
  times and the previous and next rows of the trip (`prev_*`, `next_*`;
  unparseable times keep their raw text). The planner view folds `STM_004`
  rows whose arrival is also unparseable into the `STM_003` topic. `STM_007`
  rows add the stop and the neighbouring rows' times; its feed-level summary
  (above 50 rows) adds `affected_trips`, up to 20 example rows from different
  trips (`example_<i>_*`), the most common departure-before-arrival gap
  (`typical_gap_seconds`, `typical_gap_rows`) and the five most affected stops
  (`top_stops`), and no longer repeats a trip in `example_trips`. Existing
  keys are unchanged.
- **`name_index` carries four more lookups:** `route_colors` (valid hex
  `route_color`/`route_text_color` only), `route_long_names`, `stop_codes`
  and `service_days` (weekday summary per `service_id`, or date-only
  services). Empty maps are omitted from JSON.

### Fixed

- **R9 `score_delta` now uses the R5 scoring model.** It was computed with a
  per-notice linear penalty while R5 caps each rule's penalty at 2×, so the
  reported gain was not what R5 would actually gain. It is now R5 recomputed
  without the item's closure set. Values change (on mdb-3401 `STM_003`
  1.2 → 3.1, `STM_049` 0.0 → 1.6); R5 scores are unchanged.
- **Web R9 gains were inflated on capped rules.** The browser multiplied
  `score_delta` and `pub_score_delta` by real/shown notice counts
  (`STM_003`: 827.6 / 7153.1 on a 0–100 scale). The scaling is removed; both
  deltas saturate with the R5 model, so web and CLI report the same values.

- **`validate --rule/--severity/--class` left `agency_breakdown` pointing at
  the wrong notices.** `notice_indices` are positions in `notices` and were not
  renumbered after filtering, so they could point past the end of the array.

- **The browser and `gtfs-sdk` now see `locations.geojson` areas.** The WASM path did not
  pass GeoJSON location ids and geometries to the cross-reference stage, unlike the CLI.
  In the browser and the SDK, `XFL_025` reported every Flex `location_id` as undefined,
  `XFL_031` could not fire and `STM_060` never ran. They now match the CLI.

- **`STM_001` gives planners a usable trip description.** Missing-trip notices now
  include the first and last stops, their departure/arrival times, and the stop count;
  the planner card and affected-record table use that evidence, and the trip's stop
  sequence is shown on the map instead of exposing feed-file terminology.
- **`STM_002` identifies the trip that uses a missing stop.** Notices now include
  route, service name/code and time or flexible pickup-window context so planners can locate
  the right record and distinguish a physical stop from a service area. When the
  missing stop is a `locations.geojson` area, the notice says so (`geojson_location`).
  The planner-only context can read feeds using the alternate `dropoff` window-header
  spelling; rule behavior does not change.

- **The browser and `gtfs-sdk` no longer drop findings past one million.** The
  WASM path stopped collecting notices at a global budget of 1,000,000 and
  silently dropped the rest, then counted totals and scores on what was left.
  The notices were already produced at that point, so the budget saved no
  memory. On mdb-2014 the site lost 58,836 findings and 4 rules (`OPR_024`,
  `VAT_003`, `VAT_005`, `VAT_007`), showed analytics 44.4 instead of 42.9 and
  still reported `COMPLETE`. Now it matches the CLI: 91 rules, the same totals
  in `capped_totals` and the same scores. WASM memory is unchanged (11.6 GB);
  the run takes 6% longer. Display stays capped per rule as before.

- **`SHP_014` reports the same example trip on every platform.** When several
  trips were equally far from the shape endpoint, the reported trip depended on
  hash-map order, which differs between 32- and 64-bit targets.

### Changed

- **Memory representation of notices changed for native peak-memory reduction.**
  `Notice.title` and `Notice.remediation` are now `Arc<str>`, and the
  `NoticeDetails::iter()` signature changed with the compact internal detail
  representation. The serialized JSON output and TypeScript types are unchanged.
- **Config and partial-root error text is now English.** Config validation errors and
  `PartialReport.root_structural_errors` keep their existing fields and `String`/`Vec<String>`
  shapes; only the user-facing text changed.
- **Browser error messages follow the selected language.** Running out of WASM memory,
  the 15-minute validation timeout, a crashed background worker, and an unsupported Golden
  JSON file on the comparison page used to show fixed Turkish text. They now come from the
  tr, en, ja and fr locales. Running out of memory is reported as `ResourceLimit` instead of
  `ZipUnreadable`.
- **`STM_017` skips trips whose `shape_id` is not defined in `shapes.txt`.** There
  is no shape to place the stops on; `TRP_004` (undefined `shape_id`) and
  `ARC_020` (missing `shapes.txt`) already report the problem. This came in as a
  side effect of the large-feed memory work and is now intended and tested:
  8 feeds in the 2026-10-30 corpus, none of them with a `shapes.txt`.
- **`VAT_005` needs a main network.** The rule now fires only when the largest
  trip-connected stop cluster holds at least half of the active stops. Feeds made
  of several unconnected networks of similar size have no "main network" to be cut
  off from: mdb-905 (386 stops, 34 clusters, largest 13) was reported because
  of an arbitrary choice among equal clusters. On 632 local feeds 9 of 33
  findings are dropped; the other 24 are unchanged.

### Security

- **`zip` 2.4.2 → 9.1.3.** Clears RUSTSEC-2026-0367, -0368 and -0369, which were
  ignored with a reason because they affect only archive extraction to disk; the
  analyzer reads entries in memory. The deflate backend stays `miniz_oxide`
  (pure Rust, wasm32/wasm64). Output is unchanged on the measured feeds.
  ZIP entry names without the UTF-8 flag that are valid UTF-8 (common for
  archives made on macOS, e.g. Japanese folder names) are now shown correctly
  instead of as CP437 mojibake.

### Performance

- **Native peak memory decreased on the full corpus.** On paired same-SHA feeds,
  median peak RSS decreased 6.9%, p95 decreased 20.5%, and the maximum decreased
  8.1%; median runtime was unchanged. The JSON contract remained byte-for-byte
  identical on the measured local feeds.
- Large fare and shape files: `fare_rules.txt` no longer builds a per-row map,
  `SHP_019` finds shape lines in one pass and the fare network stops copying
  existing keys. On mdb-992 the browser engine went from 48 s to 18 s (wasm32)
  and from 79 s to 24 s (wasm64); native K4 from 7.8 s to 1.1 s. Output is
  unchanged.
- `fare_attributes.txt` records keep the column list once and each row's raw
  values instead of a per-row map. mdb-992: the stage drops from 8.3 s to 1.9 s
  in wasm64 (3.9 s to 2.0 s in wasm32), the whole run from 24 s to 19.5 s
  (wasm64). Output identical on 627 feeds, 614 of them with fare_attributes and
  translations (`JPN_006`, `TRN_016`).

## [0.17.0] - 2026-10-27

This release adds three rules, bringing the registry to 619, and ships the
accumulated parser, suppression, speed-analysis, localization, Flex and MCP
fixes. The parser, suppression and speed-analysis changes were validated by the
latest full-catalog corpus run; the later output, Flex and MCP changes are
covered separately by tests and dependency audit. The crates, CLI, Python
package and web app move to `0.17.0`; `gtfs-sdk` moves from `0.7.0` to `0.8.0`.

### Added

- **`ARC_037` — non-ASCII character in an ID field.** The spec recommends
  printable ASCII for every `ID` field. One summary per file names the
  affected columns and an example; it runs on all four streamed files too.
  Low, Quality and outside the score: GTFS-JP feeds use Japanese IDs on
  purpose. MobilityData's `non_ascii_or_non_printable_char` now maps to it
  (617 rules).
- **`STP_045` — `platform_code` without `parent_station`.** The spec defines
  `platform_code` as the identifier of "a platform stop (a stop belonging to
  a station)". One feed-level summary with the count and up to five example
  stops; Info, Quality, outside the score. Maps MobilityData's
  `platform_without_parent_station` (618 rules).
- **`AGN_018` — `agency_id` empty in a single-agency feed.** The spec makes
  `agency_id` required with several agencies and "recommended otherwise".
  Info, Quality, outside the score; `AGN_014` keeps the multi-agency
  requirement (619 rules).

### Changed

- **MCP/ChatGPT intent routing is explicit.** `/gtfs` with an uploaded GTFS
  ZIP, a public feed URL or a rule ID is routed to the existing file, URL or
  rule tool. Natural-language GTFS validation requests use the same routes.
  The adapter preserves Analyzer-produced status, coverage, scores, severity
  counts, metrics and R9 order; this adds no new tool or native slash command.
- **`ARC_022` is an informational threshold, not a read limit.** Its title,
  messages and remediation now state that files above `max_file_rows` are
  still read and validated in full. The dead non-stream truncation branch was
  removed; the rule remains an unscored size notice and no longer asks
  producers to split a valid large file.
- **The Python MCP SDK floor is now `mcp>=1.30`.** Fresh installs already
  resolved to 1.30.0, but the old `>=1.20` range still permitted unsupported
  releases with published transport advisories. The server remains on
  stateless Streamable HTTP with an explicit host allowlist.
- **Full-catalog evidence was refreshed.** Run `40411348163` attempted 4,435
  feeds and downloaded 4,403; Analyzer completed all downloaded feeds while
  MobilityData Validator completed 4,390. The documented sample-feed reports,
  performance bands and resource figures now come from this run. Oversized
  `mdb-2014` remains explicitly excluded from the runnable corpus after twice
  terminating its shard at 1,282 MB compressed and 7,452 MB extracted.

### Fixed

- **`STM_017` always collapsed to one feed-level notice.** The check for
  "`shape_dist_traveled` is never used in the feed" read an in-memory row list
  that is empty in production, where stop_times live in the streamed index. A
  feed with the column filled on some trips was therefore told it never used
  it, and the affected trips were not listed. It now reads the index: a
  partially filled feed gets one notice per affected trip, and the summary is
  kept for feeds that never use the column. No score change (`STM_017` is
  outside the score).
- **`SHP_024` messages called the stop a shape.** The English, Japanese and
  French templates read "Shape '{stop_id}'"; they now name the stop.
- **Scoped roots masked findings across the whole feed.** `SHP_005` and
  `PTH_012` are aggregated to one feed-level notice before masking, so one
  decreasing shape hid `SHP_009`/`SHP_012`/`GEO_006`/`GEO_007` on every shape
  and one unreachable platform hid `PTH_013` on every station; their links are
  removed. `TRP_001` for an empty `trip_id` no longer masks anything; the
  duplicate `trip_id` variant still does. `STM_015` no longer blocks `STM_016`
  or `STM_017`.
- **Whitespace-padded `feed_info` dates hid `CAL_014`.** `" 20260301"` is still
  reported as a format violation (under `DQ_016`), but the validity window now
  uses the trimmed date, as `calendar.txt` already did.
- **`FTR_010` skipped rows with one empty leg group.** An empty
  `from_leg_group_id` does not equal a non-empty `to_leg_group_id` (and the
  reverse), so `transfer_count` is forbidden there. Rows where both are empty
  stay silent: the spec reading and MobilityData's disagree.
- **`TRP_021` treated `bikes_allowed=0` as information.** The spec reads
  "0 or empty - No bike information", so 0 now counts as missing and only
  1 or 2 carry information. The remediation no longer suggests writing 0.
- **`RTS_008` skipped colours padded with spaces.** `'FFFFFF    '` failed the
  hex check, so contrast was never measured and yellow on white went
  unreported. The format verdict stays with `RTS_006`/`RTS_007` on the raw
  value; contrast now uses the trimmed colour.
- **Speed checks stopped at stops without times.** `STM_012`/`STM_014`
  compared only consecutive stops, and `STM_061` only pairs over 10 km, so
  3.5 km between two timepoints both at 15:15 with untimed stops in between
  was never reported. Timed-to-timed spans across untimed stops are now
  measured too; consecutive pairs are not counted twice.
- **`OPR_008` omitted evidence from segments already reported as `STM_012`.**
  Repeated excessive-speed trips could show a maximum of `0.0 km/h`, no source
  line and no stop pair, and directly consecutive whole-minute zero-gap
  segments did not count at all. Both paths now contribute their measured or
  lower-bound speed, source line and stop-pair details to `OPR_008`.
- **`TRP_024` treated sub-types of one vehicle as a change.** A block
  mixing route types 3 and 715 (both buses) or 106 and 109 (both rail) was
  reported; about 96% of corpus findings were of this kind. Blocks are now
  compared by vehicle mode, extended route types reduced to their basic
  type; messages still show the raw codes.
- **`ARC_018`, `ARC_021` and `ARC_030` never ran on `trips.txt` and
  `calendar_dates.txt`.** Both files are streamed and K1 reads only their
  header; the row checks had moved to the other two streamed files but not
  these. An empty row in `trips.txt` produced `TRP_001`/`TRP_031`/`TRP_035`
  instead of one `ARC_018`.
- **`ARC_032` skipped the four streamed files.** HTML markup in
  `trip_headsign`, `stop_headsign` or any other column of `stop_times.txt`,
  `shapes.txt`, `trips.txt` and `calendar_dates.txt` was never checked; the
  rule card listed it as a known limit. Each stream now keeps the same
  per-file summary as K1.
- **Localized output leaked Turkish through `observed_value`.** Eighteen rules
  now emit raw values or language-neutral technical fields instead of
  Analyzer-authored Turkish prose. Translated messages remain localized; rule
  logic, finding counts, severities and scores are unchanged.
- **`STP_018` ignored valid zone-only Flex feeds.** `stops.txt` is optional
  when `stop_times.location_id` references a usable polygon in
  `locations.geojson`; the rule now applies the same exemption as `ARC_004`.
  Unused, malformed or non-polygon GeoJSON still does not suppress the missing
  stops finding.

## [0.16.0] - 2026-10-11

This release adds the agency breakdown and an agencies-and-publisher card,
collapses the calendar-versus-`feed_info` checks into `CAL_014` with
MobilityData's semantics, and makes every rule's `scope_key` match its
identity field so root causes can mask their symptoms. `CAL_019` and
`XFL_011` are retired (616 rules). The crates, CLI, Python package and web app
move to `0.16.0`; `gtfs-sdk` moves from `0.6.0` to `0.7.0`.

### Added

- **Report page: agencies and publisher.** A new card lists each agency's
  website, phone, email, fare page, time zone and language from `agency.txt`
  (a table when there are several) and the publisher, contact, language and
  version from `feed_info.txt`. The data comes from the new
  `ValidationResult.feed_summary` field (JSON, SDK `FeedSummary` type, Python),
  which carries up to 100 agencies plus the total `agency_count`. Feed values
  are escaped; only `http(s)` URLs and plain email addresses become links.
- **Agency breakdown (MobilityData gtfs-validator #2201).** Results carry a new
  `agency_breakdown` field in the CLI JSON, the npm SDK (`AgencyBreakdown`) and
  the Python package. Per rule it reports `finding_count` (findings before any
  display cap), `affected_entity_count` (raw records, so a feed-level summary
  counts every trip or row behind it) and `displayed_sample_count`, split by
  agency in `agency_sets`, with `unattributed` reasons (for example a broken
  `route_id`), `unsupported` (stop, shape and service scopes) and
  `not_applicable` (feed- and file-level findings). Notices resolve to an agency
  through the rule's `route_id`, `trip_id`, `agency_id` or `fare_id`; a
  single-agency feed owns routes and fares without `agency_id`. `complete` is
  false when the web app's notice budget truncated the input. The field is
  additive; severities and scores are unchanged.

### Changed

- **Python package: localized texts, English by default.** `validate_gtfs()`
  takes `lang="en"` (also `"fr"`, `"ja"`, `"tr"`), matching the CLI's `--lang`
  default, and translates `title`, `message`, `remediation`, and fatal error
  messages. 0.15.0 returned the engine's Turkish text; pass `lang="tr"` to keep
  it. An unknown language raises `ValueError`.
- The translation dictionaries and code moved from the CLI to `gtfs-core`
  (`crates/core/locales/`, `gtfs_core::i18n` behind the `i18n` feature) so the
  CLI and the Python package share them. CLI output is byte-identical; the WASM
  build does not enable the feature and its size is unchanged.
- PyPI shows a dedicated English README (`python/README.md`) instead of the
  Turkish repository README.
- **`CAL_014` is the single service-window check and is now INFO / Interop.**
  It compares each service's first and last active date with
  `feed_start_date`/`feed_end_date`, the same semantics as MobilityData's
  `service_window_outside_feed_period` (INFO). The GTFS reference recommends
  publishing schedule data outside that period, so the finding is context, not
  a defect. The message names the active window and the days before and after
  the feed period (`details.days_before`, `details.days_after`).

### Fixed

- **`CAL_014` checked only services with `calendar_dates.txt` exceptions.** It
  ran inside the `CLD_007` exception loop, so calendar-only services were never
  compared with `feed_info`; a wholly future service also skipped `CLD_007`.
  It now runs over every service that has trips, in `service_id` order.
- **`SHP_017` is scoped by shape.** Its `scope_key` carried the trip id although
  the rule's identity field is `shape_id`, so shape-scoped root causes
  (`XFL_013`, `SHP_002`, `SHP_006`, `TRP_004`) never masked it and agency
  attribution reported `UnknownShape`. The English, French and Japanese
  messages name both the trip and the shape.
- **`SHP_016`/`SHP_017` pick the same sample trip on every platform.** The
  representative trip followed hash-map iteration order, which differs between
  the 32-bit WASM build and 64-bit native builds; trips are now visited in
  `trip_id` order.
- **`VAT_006` needs at least three routes.** With one or two routes the busiest
  route always carries at least half of the trips, so the 40% threshold fired
  unconditionally.
- **`scope_key` matches each rule's identity field.** `LVL_006` and `PTH_019`
  carried the stop name instead of the stop id, so their findings were
  attributed to no agency. The registry named the checked field instead of
  the identity field for `FAR_011` (`fare_id`), `FLG_001`–`FLG_006`
  (`leg_group_id`), `LVL_007` (`level_id`), `PTH_021`–`PTH_024`
  (`pathway_id`), `STM_048`/`STM_049`/`TRF_022`/`TRF_023` (`trip_id`) and
  `TFR_008` (`timeframe_group_id`); trip- and fare-scoped findings are now
  attributed to agencies. Root-cause links that could never match were
  removed (`STM_015` → `XFL_013`/`SHP_017`, `XFL_013` → `STM_017`). A test
  now checks every fixture notice's `scope_key` against the identity field.
- **`CAL_007`, `CAL_012` and `CAL_013` are feed-level summaries.** They group
  services by gap or expiry date, but reported the date as a `Service` entity
  and `scope_key`, so the service-scoped root causes `CAL_002`–`CAL_004`
  could never match them and agency attribution looked the date up as a
  service. They are now `Feed` entities without `scope_key`; the date stays
  in `entity_id` and the services in `details.services`. The links from
  `CAL_002`–`CAL_004` that never matched are removed.
- **Root-cause links that could never match are removed.** A root cause with a
  `scope_key` masks only findings with the same value, so 59 links pointed at
  rules that carry another table's id or no `scope_key` at all (feed-level
  summaries, including those aggregated before masking): for example
  `CAL_003`/`CAL_004` → `CAL_008`/`CAL_009`/`DQ_006`, `STP_001` → `PTH_002`,
  `TRP_004`/`SHP_006` → `STM_015`/`STM_016`, `PTH_002`/`PTH_003` →
  `PTH_012`/`PTH_013` and `TRF_006`/`TRF_007` → `TRF_013`–`TRF_018`. They
  masked a finding only when ids of two tables happened to be equal (stop `1`
  and pathway `1`), which was wrong; the rule cards no longer claim them. The registry now names the identity field that
  `SHP_004` (`shape_id`), `STP_026` (`stop_id`), `FTR_001`/`FTR_004`–`FTR_011`
  (`from_leg_group_id`) and `GGL_002` (`fare_id`) already carried, so stop,
  shape and fare findings are attributed to agencies. `ARC_035`, `JPN_016`,
  `JPN_022` and `JPN_033` carried a file name or mixed ids and now report no
  `scope_key`; K2 falls back to `entity_id` only for rules with an identity
  field. Two tests guard this: a scoped root may only block rules that carry an
  id from the same table after aggregation (a composite key only matches the
  same composite key), and a rule without an identity field must not emit a
  `scope_key`.
- **`TRF_003` masks only its own transfer row.** It carried no `scope_key`, so
  one broken stop reference hid every `TRF_004`, `TRF_010`, `TRF_011` and
  `TRF_013`–`TRF_016` finding of the feed from the remediation queue. It is now
  scoped by the row's `from_stop_id|to_stop_id`, like `TRF_004`; `TRF_010`
  carries the same key. The links to `TRF_013`–`TRF_016`, which carry no
  `scope_key`, are removed.
- `CAL_014` also reports services that start after the validation date, as
  MobilityData does.
- **`STP_033` is silent without `fare_rules.txt`.** `zone_id` is optional and is
  only read by the zone columns of `fare_rules.txt`; the notice said it was
  "required for fare calculation" on feeds with no fare rules.

- **Web app and npm SDK: feed-level summaries for 22 rules.** The feed-level
  aggregation added on 2026-09-21 (`STM_036`, `TRP_005`, `FRQ_007`, `CAL_008` and
  18 more) ran only in the native pipeline. The WASM build deduplicated the raw
  per-row notices at feed level instead, so it kept one arbitrary row, lost the
  affected-record count, and rendered the row's value as the count (for example
  "2 trips have an invalid direction_id"). Both WASM paths now call the same
  `gtfs_pipeline::aggregate_feed_level_notices` as the CLI, before report scope
  and the per-rule cap, and a source-level test guards the call order.
- **Web app and npm SDK: whitespace derivatives no longer count toward the
  per-rule cap.** The WASM build capped each rule before suppressing findings
  that exist only because of padded IDs, so suppressed derivatives filled display
  slots and inflated `capped_totals`. Suppression now runs first, as in the CLI.
- **Per-entity findings no longer collapse to one notice.** `DQ_010` (agency not
  used by any route), `AGN_013` (agency language differs from `feed_lang`),
  `XFL_011` (service dates outside the `feed_info` range) and `XFL_013` (shape
  used in both directions) are reported once per agency, service or shape
  instead of once per feed; the registry deduplicated them at feed level, so
  only the first entity was shown. `ARC_004` (required file missing) is reported
  once per missing file. `XFL_011` now suppresses `CAL_019` for every affected
  service, not only the first. Feeds with several affected entities show more
  notices; scores change only through the added notices.
- **`AGN_013` has a single source.** A second check compared only the first
  agency and also fired when `feed_lang` was empty, which the rule card
  excludes; it is removed. The remaining check compares every agency.
- **`FAR_010` reports the number of overlapping fare rules.** It is emitted per
  conflicting `fare_rules.txt` row (up to 846,630 in one corpus feed) and was
  deduplicated to one arbitrary row. A feed-level summary now carries the count
  (`affected_rows`) and up to five example fare pairs (`example_fares`); the
  English, French and Japanese messages use the count.
- **Rule identity fields.** `TRP_024` declares `block_id` (it reports one notice
  per block), `TRP_021` declares none (it is a feed-level summary), and
  `VAT_001`, `VAT_003`, `VAT_006` fill `scope_key` with the route or trip they
  report. `DQ_010` reports its agency as an `Agency` entity.
- **npm SDK: rule-specific English texts for message variants.** The SDK's
  English translation used a message variant only together with a GTFS-JP
  profile, and skipped profile-specific remediations, while the CLI and Python
  package use both. Future-only GTFS-JP feeds therefore showed the generic
  `CAL_015` "fix the calendar" text in the SDK. The SDK now selects texts in the
  same order as the CLI, and a test compares both translators over every
  dictionary key. CI now runs the `sdk-en` tests, which `--workspace` skipped.
- **`CAL_008` message in English, French and Japanese.** The feed-level summary
  carries the end date in `observed_value`, but the templates read it as the
  service count ("20261007 services expire on the same date."). They now use
  `affected_services`: "12 services expire on 20261007."
- **`STM_053` representative row is the same on every platform.** The route
  summary kept the first affected trip in hash-map order, which differs between
  the 64-bit native build and 32-bit WASM, so the CLI and the web app showed
  different `line` and example trip for the same feed. It now keeps the trip
  with the lowest `stop_times.txt` line.
- **`STM_053` points to `stop_times.txt`.** Since the route-level summary its
  `file` was `routes.txt` while `line` is the example trip's first
  `stop_times.txt` row, so the location pointed to an unrelated row. `file` is
  now `stop_times.txt`, as the rule card documents, and `field` names the
  measured columns (`arrival_time|departure_time`) instead of `route_id`, which
  is not a `stop_times.txt` column.

### Removed

- **`CAL_019` and `XFL_011` (calendar range outside the `feed_info` period),
  rule count 618 → 616.** Both compared the raw `calendar.txt` range with the
  feed period and repeated `CAL_014`'s finding; `XFL_011` rated as MEDIUM what
  the GTFS reference recommends. `CAL_014` keeps the check with
  MobilityData's active-date semantics. The identifiers are retired and cannot
  be reused.

## [0.15.0] - 2026-09-30

This release carries the multi-feed rule-semantics triage of 2026-09-21 into every
distribution channel. The web app has run it since then; the CLI, crates, SDK,
and Python package now report the same notices and scores. Most changes remove
double counting and score penalties for optional or context-only facts, so
Quality scores rise for many feeds while Spec findings and the publishability
verdict are unchanged. The triage was checked on the full MobilityDatabase
corpus (run 35634998374, 4,301 feeds completed by both validators).

### Added

- **Python package `gtfs-analyzer` on PyPI.** `validate_gtfs()` runs the same
  Rust pipeline as the CLI and returns the result as a dict; one abi3 wheel per
  platform covers CPython 3.9+. `gtfs_analyzer.__version__` comes from the
  native module, so it always matches the engine.
- **`disabled_rule_ids_gtfs_jp` config key and `--disable-rule-gtfs-jp` CLI
  option.** Rules listed there are dropped only when the feed is detected as
  GTFS-JP, so a check that Japanese publishing practice makes meaningless can be
  turned off without changing what feeds elsewhere report. The general
  `disabled_rule_ids` list still applies to every feed, and both lists reject
  unknown ids and Spec-class rules. The SDK exposes the same option.
- **Exclude a rule straight from the finding.** Each finding in the fix page
  carries a labelled "exclude" button, and a bar on both report pages lists what
  is excluded, states that the scores cover the remaining rules only, and brings
  a rule back on click. Spec rules have no button.

### Changed

- **Rules reclassified as INFO Analytics and excluded from scoring.** They
  describe the feed's context rather than a defect, so they stay visible but no
  longer lower the Quality score:
  - calendar freshness: `CAL_009` (all services expired, was CRITICAL),
    `CAL_015`, `CAL_017`, `CAL_024`; `CAL_007` (gap in service) drops from
    MEDIUM to INFO;
  - service shape: `DQ_013` (too few trips), `TRP_013` (route with one trip),
    `CLD_006` (many exception days), `STM_045` (departure beyond the service-day
    window), `STM_053` (many consecutive stops with the same time);
  - distances and speed already owned by other rules: `STM_021`, `STM_026`,
    `OPR_008`;
  - telemetry: `ARC_006` (optional file present), `ARC_022` (more than 1,000,000
    rows).
- **Score removed where the same fact was already scored, or the field is
  optional.** Severity and visibility are unchanged; only the score weight is
  zero: `ATR_001`, `DQ_006`, `RTS_017`, `TRP_011` (optional shape and headsign
  data), `STP_022`, `STP_039`, `STM_017`, `PTH_008`, `PTH_009`, `PTH_025`,
  `PTH_029`, `GEO_009` (duplicate of `SHP_012`), `CAL_014`, `CAL_019`,
  `XFL_011` (duplicate calendar-window scores), `OPR_007`, `STM_035` (duplicate
  loop-pattern scores). `ARC_010` (UTF-8 BOM) is INFO and no longer scored.
- **Conditional zero weights instead of double penalties:** `TRP_026` scores
  nothing when `OPR_011` is present, and `OPR_006` nothing when `STM_033` is
  present, since each pair reports one root cause. Both stay fully weighted on
  their own.
- **`SHP_021` (negative or non-numeric `shape_dist_traveled`) is Spec, not
  Quality**, matching the field definition. `CAL_018` drops from LOW to INFO.
- **`XFL_027` is an INFO Interop notice.** When a route's cEMV flag and Fares v2
  disagree, GTFS precedence makes Fares v2 authoritative, so the notice now says
  so instead of calling the feed contradictory.
- **23 high-volume rules are aggregated** at feed, file, trip, or pathway
  level instead of one notice per row: `STM_036`, `DQ_021`, `ARC_012`,
  `CLD_003`, `SHP_005`, `STM_008`, `STM_022`, `STM_047`, `STM_053`, `PTH_007`,
  `PTH_012`, `TRP_003`, `TRP_005`, `TRN_001`, `STP_004`, `STP_005`, `STP_032`,
  `STP_042`, `TRF_005`, `TRF_019`, `FRQ_007`, `CAL_008`, `GGL_001`. The same
  feeds fire; each aggregate carries its count and example rows, and the example
  list no longer repeats a trip. Corpus notices fell from 38.5 million to 24.8
  million. The executive report summarises high-volume analytics evidence.
- **Fewer false positives:**
  - `DQ_018` and `DQ_019` no longer check the case of `agency_name` or
    `feed_publisher_name`; institution names are often acronyms.
  - `SHP_015` no longer reports shapes with fewer than three points; a
    two-point shape is valid.
  - `CLD_007` is skipped for calendars defined only by `calendar_dates.txt`.
  - Services that start entirely in the future no longer trigger the feed-window
    checks (`CAL_019`, `XFL_011`); their freshness belongs to the calendar
    analytics rules.
  - A single agency is no longer reported as unused when routes leave
    `agency_id` blank, which the spec allows for single-agency feeds.
  - When a trip needs `shapes.txt` because of continuous pickup or drop-off,
    only `TRP_019` (Spec) reports it; the `ARC_020` recommendation no longer
    fires on top.
  - The `stop_access` remediation (`STP_024`) no longer suggests the value 2,
    which GTFS does not define; `STP_026` (Spec) accepts only 0 and 1.
- The spec baseline is google/transit `3c9e7b90`: `shapes.txt` is Conditionally
  Required (google/transit#660), already enforced by `TRP_019`.
- READMEs report the current **618-rule** catalog.

### Removed

Rule count 624 → 618. Each identifier is retired and cannot be reused.

- **`STM_013` (mixed intermediate-stop time coverage).** It treated an optional
  untimed intermediate stop as a HIGH Quality defect, so timing-point feeds such
  as Unitrans were systematically penalized. `STM_034`, `STM_047`, and
  `STM_015`/`STM_016` keep the enforceable row, timepoint, and endpoint
  requirements.
- **`STP_027` (`stop_access` not set on a pathway station).** `stop_access=0`
  and an empty value are both valid; the field is optional.
- **`TRP_033` (trips sharing a `block_id` carry different route types).** It
  reported the same fact as `TRP_024`.
- **`FAR_009` (fare has no route rules).** `fare_rules.txt` is optional, and a
  single general fare without rules is a valid model.
- **`XFL_017` and `XFL_026` (cEMV flag checks).** Under GTFS precedence a
  route's `cemv_support` overrides the agency's, and Fares v2 overrides both, so
  neither difference is an error.

### Build and release

- The engine version has one source, `[workspace.package] version` in the root
  `Cargo.toml`; `node scripts/bump-version.mjs X.Y.Z` writes the remaining copies
  and a CI check compares them all.
- PyPI releases are built only from a `vX.Y.Z` tag and started by the release
  workflow, so every channel ships the same commit. (PyPI 0.14.0 had been built
  from `main`, 138 commits after the `v0.14.0` tag.)
- CI setup lives in two composite actions and the nightly toolchain for the
  threaded and memory64 WASM builds is pinned by date.

## [0.14.0] - 2026-09-20

This release consolidates the GTFS-JP profile and coverage contract, rule-selection
configuration, fare and calendar correctness fixes, and the synchronized Rust,
CLI, WebAssembly, UI, and SDK surfaces.

### Added

- **`FRL_009` — origin/destination fare coverage incomplete** (Medium/Quality,
  rule count 623 → 624). In a zone-based `fare_rules.txt` model, every zone pair
  a trip actually connects (boarding stop before alighting stop) must match a
  fare rule, using GTFS v1 wildcard matching on `route_id`, `origin_id`, and
  `destination_id`. Reverse or same-zone pairs that no trip serves are not
  required. Catch-all and route-uniform fares, routes reachable by a
  `contains_id` rule, routes with unzoned or Flex stops, and Fares v2 are out of
  scope. A pair is only required when boarding is allowed at the origin and
  alighting at the destination (`pickup_type`/`drop_off_type` ≠ 1).
- **`disabled_rule_ids` config key and `--disable-rule` CLI option.** Listed
  rules are removed after analysis and before reporting, so they affect neither
  notices, scores, report views, nor the R9 queue. Native, WASM, and SDK apply
  the same filter, and the web app has a "Hidden rules" settings field. Unknown
  or retired ids and Spec-class rules are rejected with an `InvalidInput`
  error, so a typo cannot silently disable nothing and the publishability
  verdict cannot be hidden.
- **`JPN_033` — reserved GTFS-JP namespace in custom names** (Medium/Interop,
  rule count 623 → 624). When the GTFS-JP detection gate is open, a custom file
  or column that uses MLIT's reserved `jp` namespace is reported: `*_jp` files
  and `jp_*` columns under V3, the broader `*jp` / `jp*` forms under V4, and
  only the shared `*_jp` / `jp_*` subset under Auto. Official GTFS-JP files
  (including the legacy `routes_jp.txt`) and parser-known official columns are
  allowlisted — among them `jp_office_id` on `trips.txt`, which Tokyo Toei and
  other publishers use alongside `routes.txt`. Misspelled lookalikes are still
  reported. The finding never feeds back into GTFS-JP detection, and the native
  CLI, WASM, and SDK see the same custom-file headers.
- **`JPN_032` — V3 `agency_id` is not a Corporate Number** (Medium/Interop,
  rule count 624 → 625). With the explicit V3 profile, `agency_id` must be 13
  ASCII digits, optionally followed by `_` and a non-empty branch suffix. No
  grammar is invented for the suffix, an empty `agency_id` remains `JPN_011`,
  and whether the number belongs to the operator is not checked. V4 and Auto
  are unaffected.
- **GTFS-JP machine-checkable coverage badge.** With an explicitly selected V3
  or V4 profile on a detected GTFS-JP feed, the UI shows
  *100% Machine-Checkable Coverage (human review and recommendation-only
  provisions excluded)*. The claim is generated from
  [`spec-audit/gtfs_jp_provisions.tsv`](spec-audit/gtfs_jp_provisions.tsv):
  39 MLIT provisions, 32 of them mapped to Analyzer rules, each with its source
  document, version, comparison date, and page or section anchor. A fail-closed
  CI check rejects an unmapped machine-checkable provision, an unknown rule id,
  or a JPN rule missing from the inventory, and a drift check keeps the
  generated UI data in sync. Auto never shows the badge, and a feed's R1
  `coverage_complete` flag plays no part in it. The legacy `routes_jp.txt`
  checks (`JPN_015`) still run in Auto and V3 but sit outside the normative
  denominator. Contract:
  [`docs/gtfs-jp-automated-coverage.md`](docs/gtfs-jp-automated-coverage.md).

### Changed

- **GTFS-JP future-only feeds:** when a detected GTFS-JP feed has no active
  service date on or before `today`, `CAL_015` is emitted once as a zero-penalty
  INFO notice with its own "no action needed" text in every locale
  (`CAL_015.future_only_jp`), and `CAL_017`, `CAL_024`, `TRP_023`, and
  `FIN_016` are suppressed. Publishing the next timetable generation as a
  separate dataset before it takes effect is the recommended Japanese practice.
  Non-JP feeds and GTFS-JP feeds that already have current service keep the
  existing checks.
- **`STP_033` is no longer reported when the feed proves uniform fare coverage**
  (a single fare without `fare_rules.txt`, a catch-all rule, or a route-uniform
  rule for every served route). Zone-based or ambiguous fare models keep it.
- **`CAL_024` no longer reports a service that has not started yet** (its first
  active date is after `today`), such as next season's timetable in the same
  dataset. A started service with no activity in the next 7 days and expired
  services are still reported; an entirely future feed is covered by
  `CAL_015`/`CAL_017`/`TRP_023`.
- **Flex on-demand trips:** `PDW_006` now reports overlapping windows in the
  same trip and zone only when both rows share a role (both open for pickup or
  both open for drop-off), as the spec's overlap constraint requires; a
  pickup-only and a drop-off-only row sharing one window is the spec's
  single-zone example. `DQ_006` and `RTS_017` ignore trips made only of Flex
  zone or location-group rows, which have no fixed path to shape.
- **Translation `record_id` checks cover the newly accepted tables.** `TRN_004`
  and `XFL_014` now verify that a translated `location_groups`, `booking_rules`,
  `areas`, `networks`, `fare_media`, or `rider_categories` record exists
  (only when that file yielded ids, so an unreadable file cannot flag every row).
- **Plainer Japanese texts for the 30 rules most frequent on Japanese feeds**
  (measured on 635 GTFS-JP feeds of corpus run 35377373835). Each now says in
  everyday terms what is missing and whether the field is optional (任意) or
  needs no action (対応不要); `STM_053` gained its missing Japanese text.
- `RTS_019` and `FIN_018` messages and remediations are shorter and state that
  they are quality recommendations (`FIN_018`'s fields are optional in the spec).
- `translations.txt::table_name` and `field_name` validation now uses the generated
  official GTFS schema catalogue, including `location_groups.location_group_name`;
  new official tables no longer require a hand-maintained translation whitelist.
- **A missing `fare_attributes.agency_id` in a multi-agency feed is now reported
  only by `AGN_011`** (Critical/Spec), the rule that already carried this
  conditional requirement. `FIN_013` stays an INFO recommendation for
  single-agency feeds. `AGN_011` now also counts fare rows whose `fare_id` is
  empty (`FAR_012` still reports the empty id), so such a feed can newly become
  non-publishable. Its remediation text now mentions fare records.
- READMEs report the current **624-rule** catalog, list `JPN_032`/`JPN_033` in
  the GTFS-JP rule tables, and use the qualified coverage badge wording.
- Corpus-audit workflow artifacts are retained for 30 days instead of 90.

### Removed

- **`BKR_002` (prior_notice_start_day requires prior_notice_last_day), rule
  count 624 → 623.** This was not
  required by the GTFS specification and produced a false positive for valid
  `booking_type=1` rows. The identifier is retired and cannot be reused.
- **`STP_025` (stop_name has leading or trailing whitespace), rule count
  625 → 624.** It reported, per stop, a fact `DQ_016` already reports for every
  field of `stops.txt`. On 1,366 corpus feeds it fired in 481, and in all 481
  `DQ_016` fired too, so the same whitespace counted twice in the Quality score.
  `stop_name` whitespace remains visible in `DQ_016`'s affected fields and raw
  samples. The id is retired and cannot be reused.

### Fixed

- **`STM_047` now checks `arrival_time` and `departure_time` independently when
  `timepoint=1`.** A single missing field is reported with the missing field in
  the notice; malformed values remain owned by `STM_003`/`STM_004`, and the
  overlapping `STM_034` notice is suppressed for the same row.
- **`STM_047` messages are now field-specific in the CLI and UI locales.**
  English, Japanese, and French output distinguishes a missing arrival time,
  departure time, or both, including the remediation text.
- **The oversize-upload message states the real limit.** It said "1024 MB" in
  every locale while the enforced limit is 512 MiB; the message is now
  parameterized from the actual limit in all four locales.
- **`TRF_011` no longer reports a transfer to a (0,0) placeholder stop.** A stop
  at Null Island produced findings such as a "5,590 km" transfer between two
  adjacent stops; the pair is now skipped and the broken coordinate is left to
  `GEO_016`. Severity is unchanged: of 21 transfer pairs beyond 10 km measured in
  three corpus feeds, the 12 coordinate errors were already reported by
  `GEO_016` or `GEO_009`/`SHP_024`, and the other 9 had sound coordinates.
- **`FRL_003`/`FRL_004`/`FRL_005` whitespace derivatives are suppressed again.**
  These aggregated findings wrote `"ADR  (14 rows)"` into `observed_value`, and
  the whitespace suppression read that text as the zone id, so it never matched:
  a `fare_rules.txt` zone reference differing from `stops.txt` only by
  surrounding whitespace stayed a Critical/Spec finding next to its `DQ_016`
  root. Measured on 1,366 corpus feeds, this was 20,452 findings in 7 feeds and
  decided publishability in all 7. `observed_value` now carries the raw id and
  the repeat count moves to `details.affected_rows` (same for `FRL_001`); the
  message text is unchanged. `FRL_001` whitespace suppression now looks up only
  `fare_attributes.txt` ids, so a genuinely undefined `fare_id` with surrounding
  whitespace is no longer mistaken for a whitespace artefact.
- **A `calendar.txt` date padded with whitespace no longer switches the service
  off.** Fixed-width exports pad the last column (`end_date = "20271231    "`);
  the date was rejected, the service had no date range, and every trip on it
  was reported by `TRP_026`. The `CAL_003`/`CAL_004` verdict is still made on the
  raw value and suppressed under its `DQ_016` root, but the service record now
  keeps the trimmed date, as weekday flags already did for `CAL_006`. On 30
  corpus feeds this removed 271,102 `TRP_026`, 14,631 `OPR_011`, 1,713 `RTS_016`
  and 468 `CAL_024` findings, and surfaced calendar findings the padding had
  hidden (`CAL_010` +8,196, `CAL_009` +5,086); every change matches the same
  feeds with all whitespace trimmed.
- **A date that stays invalid after trimming is no longer hidden as whitespace
  noise.** `" 2027-12-31 "` was treated as a whitespace-only parse failure, so
  the Critical/Spec `CAL_004` finding was suppressed. Date fields now pass the
  same trimmed-value check as numeric and enum fields.
- **Findings caused only by a whitespace-broken ID join are declared at their
  root instead of reported per row.** IDs are still compared raw (`"R1  "` is not
  `R1`), but when a join fails only because one side is padded, the downstream
  findings are now suppressed and counted on the `DQ_016` root of the file that
  carries the whitespace — which may differ from the finding's own file:
  `routes.route_id = "R1  "` declares `TRP_011` (trips.txt) at routes.txt. If
  that file has no `DQ_016` root, nothing is suppressed. Each rule keeps its
  genuine findings (an unnamed route, an undefined service, a stop no trip
  uses): `TRP_011`, `TRP_026`, `TRP_003`, `OPR_011`, `CAL_011`, `STP_020`,
  `SHP_018`, `SHP_019`, `XFL_002`, and the route-level `XFL_012`, `RTS_016` and
  `OPR_004`, which are suppressed when any trip of the route joins after
  trimming. `CAL_024` is left out because its 7-day window needs today's date.
- **Speed and headway findings no longer fire because whitespace hid the route
  type.** When a trip's route could not be found, the route type fell back to
  bus: all 243 rail routes of one corpus feed were checked against the 120 km/h
  bus limit and the 240-minute bus headway. The computation is unchanged; a
  finding is now re-checked against the route the trimmed id resolves to and
  declared at its `DQ_016` root only if it would not exist there. `STM_014`
  keeps a segment when any contributing trip exceeds that threshold, `OPR_008`
  keeps a trip with more than one such segment, and `OPR_001` uses the rail
  headway limit.
- Not suppressed on purpose: when the trip join itself is broken, `OPR_009`
  night-service summaries and `STM_014` segments are keyed by trip instead of
  route. The information is real, only mis-keyed; keying it correctly would
  mean trimming IDs. Suppressing `OPR_009` in an earlier draft removed a
  route's night service from the report entirely.
- Measured together with the `FRL` and `calendar.txt` date fixes above and the
  `STP_025` removal on 1,258 corpus feeds whose archives did not change between
  runs: findings 10,094,908 → 9,772,915 and 6 feeds became publishable.
  Findings that vanish when every field is trimmed fell from 340,097 to 4,594;
  none moved away from, or fell below, the same feed with all whitespace
  trimmed. What remains is mostly deliberate: the `DQ_016` roots themselves,
  padded URL and colour values (#92), and trip-keyed `OPR_009` summaries.
- **Fatal messages follow the selected language.** A fatal result carried the
  pipeline's Turkish text whatever `--lang` said, and the web UI translated the
  heading but showed the Turkish sentence below it. Fatal errors now carry a
  `params` object (`variant` plus the values in the message), and the CLI, the
  SDK and the UI fill a per-language template for each of the 16 variants of
  `ZipUnreadable`, `DecompressionLimit`, `ResourceLimit` and `InvalidInput`,
  the same way notices are translated. The ZIP library's own error text is kept
  as `{detail}`. Turkish output is unchanged, and a variant without a template
  keeps the original text. `params` is a new, additive field in fatal JSON.
- **An optional trip ID that holds only whitespace is now treated as absent.**
  `block_id`, `shape_id`, `jp_office_id` and `jp_pattern_id` are still compared
  raw (#85), but a value such as `" "` is an empty field, not an identifier. Two
  corpus feeds carried `block_id = " "` on all 340 trips, which put every trip on
  one vehicle and produced 286 `TRP_022` overlapping-block findings each; the
  same pattern in `shape_id` produced `SHP_019`. The whitespace itself is still
  reported by `DQ_016`.
- **The Turkish `GEO_016` title states the threshold the code applies.** It
  said `|lat|<1 AND |lon|<1` while the rule, and the English, Japanese and French
  titles, use 0.1.
- The README Python example now loops over a folder of feeds, calls the
  `gtfs-analyzer` binary from `PATH` and continues past a fatal feed.
- **Exported reports carry the correct app version.** The UI package was still
  at 0.13.0 after the 0.13.1 release, so the build stamped `app_version`
  0.13.0 into exports.

## [0.13.1] - 2026-09-15

This release contains the accumulated validator, corpus-audit, GTFS-JP, SDK,
and documentation work completed after 0.13.0. It includes 49 commits across
the Rust engine, CLI, WASM/npm distribution, audit tooling, rule cards,
locales, and regression fixtures.

### Added

- **`LOC_012` — invalid locations document** (rule count 613 → 614). A
  locations file that cannot be read, is not JSON, is not a FeatureCollection,
  or has no `features` array now has a rule whose title describes the failure.
  `LOC_001` is reserved for an actually unsupported `geometry.type`.
- The corpus audit can now dispatch `auto`, `v3`, and `v4` as an explicit
  workflow choice. Auto remains the default parity run; profile results are
  written separately to `analyzer_profiles`, `profile-summary.json`, and
  `profile-rules.json`, and provenance records the profiles that were actually
  used.
- The audit bundle now records run id, attempt, ref, analyzer commit,
  MobilityData version, shard count, and manifest SHA-256. GitHub archives the
  result bundle as an `audit-<run-id>` prerelease and retains artifacts for 90
  days.

### Fixed

- **Attribution references now retain the right granularity.** `ATR_010`,
  `ATR_011`, and `ATR_012` report each broken row when the optional
  `attribution_id` is absent, so a feed with 26 dangling `trip_id` values no
  longer collapses to one notice. Systemic `ATR_001` and `ATR_003` violations,
  and mutually exclusive `ATR_009` violations, remain one notice per file but
  now include the affected row count. The corpus increase is only 25 notices;
  the large systemic counts are no longer repeated as identical messages.
- **`TRP_004` is aggregated by `shape_id`.** One notice is emitted per
  distinct dangling shape, with the affected trip count and an example trip,
  reducing 70,135 repeated notices across 29 feeds. Whitespace-only
  `shape_id` values are treated as empty fields and remain owned by `DQ_016`.
- **`TRF_011` is aggregated by stop pair.** The rule now reports one finding
  per affected origin/destination pair with the contributing transfer rows,
  reducing the tfs-789 example from 829 notices to 57 while preserving the
  2,000 m threshold and deterministic output.
- **Streaming row-length validation covers `trips.txt` and
  `calendar_dates.txt`.** `ARC_012` now reaches the same malformed-row cases
  on both streaming paths; the mdb-2013 and mdb-3360 parity cases are covered
  by regression tests.
- Empty `pickup_type` and `drop_off_type` values are interpreted as the GTFS
  implicit zero inside Flex windows. Malformed non-empty values still produce
  their enum findings, and absent columns are left to the required-column
  rules. Malformed rows continue through field-level parsing deliberately so
  the report retains the actionable findings from the row.
- **Whitespace-derived findings are suppressed at the source.** K2, K4, K7,
  the CLI, and WASM now share whitespace metadata and suppress a validator
  notice only when the trimmed value passes that field's validator and a
  declared `DQ_016` root exists. URL, email, and fare validators no longer
  duplicate that root; the Critical `AGN_003` path remains unchanged pending a
  separate measurement.
- `XFL_002` now compares against stop-time identifiers from the table it
  actually checks, recovering 108 Renfe findings that were previously hidden
  by a trips-table lookup. `XFL_006` sorts service IDs before emission, making
  observed values and messages stable across repeated runs.
- **Translation field validation follows the specification.** `TRN_002`
  checks whether `field_name` is a real column in the named table, including
  extension columns, and `TRN_011` checks the generated field type rather than
  a substring heuristic. `JPN_019` shares the same predicate. This removes
  1,900 false `TRN_002` findings and 50 false `TRN_011` findings from the
  measured corpus while retaining genuine unknown-field errors. `TRN_016`
  details now include up to five concrete unmatched examples in every locale.
- **ZIP failures identify the failing layer.** Unreadable archives now
  distinguish a missing end-of-central-directory record, a missing central
  directory, and an intact directory with a broken local header, including
  the offending entry and offset when available. ZIP64 archives are left to
  the library because their 32-bit escape fields cannot be diagnosed safely.
- **GTFS-JP validation is gated by independent detection.** The detector is
  recalculated after `stops.txt` is parsed and recognizes physical `*_jp.txt`,
  feed language, `ja-Hrkt` translations, the `agency_lang` + `Asia/Tokyo`
  combination, and kana in `agency_name` or `stop_name`. This breaks the
  circularity where `JPN_023`–`JPN_025` could not report wrong metadata. In the
  4,311-feed measurement, all 635 Japanese feeds were detected and no
  non-Japanese feed fired a signal; the five previously missed Japanese feeds
  were recovered.
- Explicit `v3` and `v4` profiles still pass through the shared JP detection
  gate, so profile selection does not make ordinary feeds emit JPN notices.
  Japanese V3 route validation now requires numeric `route_type = 3`; the
  previous bus-majority and extended-bus heuristic is gone. V4 remains outside
  that V3-only rule.
- **GTFS-JP aggregation and evidence are corrected.** `JPN_026` emits one
  finding per currency, while `JPN_028`, `JPN_029`, and `JPN_030` emit one per
  `(table, field, source_value)` with affected-record counts and examples.
  When both `ja-Hrkt` and `ja` are missing for the same value, one aggregate
  `JPN_028` finding represents the pair. `JPN_031` no longer treats unknown or
  whitespace-only fare-zone references as regional-scope evidence; the generic
  fare-reference finding remains authoritative.
- `FAR_013` is now `Info/Quality` instead of `Low/Spec`. The fare-attributes
  price field has no specification provision requiring ISO-4217 decimal
  precision; the enforceable fare-products amount rule remains `FPD_007`.
- `AGN_008`, `AGN_009`, and `FIN_004` no longer repeat a whitespace root when
  their trimmed values are valid. `LOC_001` no longer describes a non-JSON
  document as an invalid geometry type, and its technical detail is kept in
  the message and observed value rather than being presented as data.

### Performance

- `TRN_016` builds target values once per `(table, field)` instead of rescanning
  the target table for every translation row. On mdb-865 (776,265 translation
  rows), K4 fell from 98,420 ms to 1,041 ms and whole validation from 129 s to
  47 s with identical output.
- Early whitespace suppression removes derivative notices before they enter the
  aggregation and serialization paths. The change is wired through native,
  CLI, WASM, and SDK paths and is covered by cross-runtime tests.
- GTFS-JP aggregate output materially reduces large-feed cost. Across 590
  Japanese archives total notices fell from 2,102,555 to 211,854, with
  `JPN_029` falling from 1,901,271 to 10,570 while all affected records remain
  in aggregate counters. On the largest feed, `JPN_029` fell 531,569 → 165,
  JSON output 402 MB → 21 MB, peak RSS 2.10 GB → 767 MB, and the measured wall
  time 2.93 s → 1.18 s.

### Validation and documentation

- The 18th full-catalog run completed 4,311/4,311 testable feeds. README
  corpus figures now use that run: 4,343 catalog entries, 4,311 testable,
  4,298 completed by both validators, and 426 rules with findings. The
  comparison now includes total wall time and explains why one median speed
  multiplier is misleading across feed sizes.
- The spec-audit ledger now records the complete adjudication of the
  Spec-absent bucket, the remaining mapped-but-absent cases, attribution and
  stop-area verdicts, and implementation-limit cases caused by partial
  MobilityData runs. Aggregate rules are registered with their measured
  comparison semantics instead of being reported as under-counts.
- The five non-Japanese feeds that could be affected by the expanded
  translation-field set were read from their archives. Two Spanish feeds do
  translate `feed_publisher_url`, so `TRN_002` drops from eight to four there;
  both remain unpublishable for their separate `feed_contact_url` findings,
  and the other three feeds are unchanged. Missing optional `agency_lang`
  remains explicitly out of scope because no corresponding GTFS rule exists.
- Rule cards, localized rule messages/remediations, README translations,
  translation examples, code references, and the shared-fixture ledger were
  regenerated and re-anchored. Locale export/parity, card consistency, and
  all four interface languages are covered by CI.
- The GTFS-JP package has dedicated profile, detection, aggregation, fare-zone,
  locale, native/WASM, and SDK parity fixtures. The final sweep covers
  635 Japanese feeds across `auto`, `v3`, and `v4`; BART, TriMet, and VBB stay
  silent behind the detection gate.
- The Linux platform comparison is documented with its actual evidence
  boundary: the historical Ubuntu artifact used an older analyzer commit, so
  no threshold or analytic behavior was changed on the basis of an unrepeatable
  cross-platform claim.

### Release

- Rust engine, CLI, configuration, rules, pipeline, and WASM version surfaces
  move from `0.13.0` to `0.13.1`; `gtfs-sdk` moves from `0.4.0` to `0.4.1` and
  reports engine `0.13.1`. `gtfs-wasm` remains `publish = false` and is shipped
  through the SDK; the private UI package intentionally remains `0.13.0`.
- The final SDK package contains nine allow-listed files and passes the package
  size, smoke, WASM32/WASM64 determinism, locale, Rust, and UI gates. The
  packed/unpacked CI limits are now 1,000,000 / 3,000,000 bytes with the
  allowlist check unchanged. The published package is `gtfs-sdk@0.4.1`.

## [0.13.0] - 2026-09-09

This release consolidates the validator triage fixes and aligns the Rust engine,
Web UI, and npm SDK version surfaces.

### Fixed

- Report malformed numeric and enum values that previously could be silently
  discarded, including fare prices, continuous route fields, and trip fields.
- Keep `translations.field_value` checks tied to typed trip and stop-time data,
  including trip-specific `stop_sequence` references.
- Separate missing location-group headers from blank values so `ARC_025` owns
  missing columns and `XFL_032`–`XFL_034` own present-but-empty values.
- Align fare-media guidance with the current enum meanings and only recommend
  names for transit cards and mobile apps.
- Accept zero-valued `ic_price` and document that the Google extension belongs
  to `fare_attributes.txt`.
- Add regression coverage for textual fare prices producing `FAR_002`.

### Documentation

- Synchronize rule cards, localized guidance, README files, and the provision
  triage ledger with the current validator behavior.

## [0.12.0] - 2026-09-01

A validator-behaviour release, driven by two full-catalog audit runs over the
4,332 GTFS Schedule feeds in the MobilityDatabase catalog. Notice volume across
the corpus drops from 39.26M to 37.28M against an identical set of archives, and
no rule went silent.

### Added

- **`ARC_035` — required file is empty** (Critical/Spec, rule count 611 → 612).
  "Is the required file present?" tested existence, not content, so a 0-byte
  `stop_times.txt` counted as present. Only `ARC_009` saw the emptiness and it is
  Quality, so the publication gate (`Spec ∧ Critical`) never fired: deleting a file
  was penalised while emptying it was not. The rule carries `ARC_004`'s Flex
  exemption for `stops.txt`. It fires on 34 feeds in the corpus and lowers the
  publication score on all of them, eight going 100.0 → 92.6.

### Fixed

- **Wrapped feeds never streamed `stop_times.txt`.** K1 strips an archive's root
  prefix and processes the entry under its bare name, while K2 re-opens the ZIP to
  stream large files and looked it up by that stripped name — which matches nothing
  in a wrapped archive, so the file was silently counted as empty. All 44 feeds that
  emit `ARC_024` had zero `STM_*` findings, and every stop looked unserved:
  `mdb-3459` reported 678 `STP_020` findings that were pure false positives.
  `RawFile` now carries the real ZIP entry name. Corpus effect: `STM_*` 15,105,004 →
  15,166,425, `STP_020` −31,532, `RTS_012` −3,610.

- **`TRP_015` contradicted the specification and has been redefined.** It asserted
  that a block must contain at least two trips; the GTFS Schedule Reference says
  "a block consists of **a single trip** or many sequential trips … defined by shared
  service days and block_id". The rule fired once per trip and produced 1,549,904
  notices across 675 feeds — 3.9% of the corpus — with no MobilityData counterpart.
  Block identity is now the spec's `(block_id, service_id)` pair, a single-trip block
  is silent, and one feed-level notice is emitted only when no block groups any trips
  at all. Corpus effect: 1,549,904 → **109**.

- **`OPR_017` claimed a distance it could not measure.** Zero does not mean "measured
  and zero"; it means unmeasurable, and this rule makes a distance claim. Each of the
  three observed causes is already reported by another rule — the trip stopping twice
  at the same dock (`STM_035`), stops at Null Island (`GEO_016`), single-stop trips
  (`STM_033`). Measured on a same-archive sample of 73 feeds: 25,921 → 20,359, with 35
  feeds going fully silent and genuinely short trips untouched.

- **`STP_031` compared stop name and description with ASCII-only case folding.**
  The two sides are user text, so the rule was blind in every alphabet with
  diacritics. On `mdb-1000` normalising case gives 6 matches and MobilityData reports
  6, while we reported 4 — the two missed carried `ł`/`Ł` and `ń`/`Ń`. Turkish is
  covered for the symmetric pairs; dotless i stays out of scope because Unicode's
  locale-independent casing is asymmetric there.

- **`ARC_023` only saw nested ZIPs in the archive root.** Five feeds carry their
  whole GTFS inside a subdirectory ZIP and reported nothing but "required file
  missing". Firing feeds 7 → 12.

- **`ARC_007` now reports GTFS-named files with a wrong extension in subdirectories**
  (`agency.csv`), while staying silent on a repository ZIP's `LICENSE`/`README.md`.

- **Header-only files on the stream path were invisible.** Of the four files K1 reads
  only headers for, `shapes.txt`'s K2 branch required `raw_text` — always `None` for
  exactly those files, so the branch was dead code — and `trips.txt` had no check at
  all. Their 0-byte form was already caught, so the gap was precisely "header
  present, no data rows".

### Changed

- **`ARC_009` now reports optional files only**, at a fixed Info severity. Its
  critical arm moved to `ARC_035`; severity could be varied per file but class could
  not, which is why a Critical-but-Quality finding never reached the publication gate.

### Internal

- The MobilityData parity tooling stopped reporting aggregated rules as under-counts.
  `AGG_RULES` 32 → 42 entries, each with the measurement behind it, plus a
  `calendar_dates.txt::exception_type` context and a `missing_trip_edge` by-design
  verdict. No validator behaviour changes there.

## [0.11.1] - 2026-08-30

### Changed

- **`gtfs-wasm` aligned to `0.11.1` and `gtfs-sdk` bumped to `0.2.2`.** The SDK now
  reports and bundles the same `0.11.1` engine as the Rust release.

- **All five publishable Rust crates are `0.11.1`.** The release carries the validator
  fixes committed after the `0.11.0` crates.io publication, including pathway distance
  resolution, translation reference validation, and corrected notice placeholders and
  source-file locations. `gtfs-wasm` remains `publish = false` and is distributed through
  the npm SDK.

- **`gtfs-sdk` bumped to `0.2.1`.** The published `0.2.0` reports
  `getVersion() → { sdk: '0.2.0', engine: '0.10.0' }` while the engine it wraps is
  `0.11.0`; the corrected string was committed but never republished, so the same
  version number carries two different contents on npm and in the tree. The bump also
  carries what has accumulated since `0.2.0` was packed: the GTFS-JP profile note in
  the SDK README (`'v3'` / `'v4'` / `'auto'` select the validation scope — the SDK does
  not infer a feed's official GTFS-JP version), and the English rule messages, whose
  placeholders the SDK's `sdk-en` WASM build embeds. Several of those messages rendered
  with empty values before this release (`Route '' has no weekend service.`), and the
  GTFS-JP kana rules now report the file their line number belongs to.

## [0.11.0] - 2026-08-28

The npm `gtfs-sdk` package is not republished in this release. Its WASM build
embeds English only (`sdk-en` feature reads `en.json`), so French changed nothing
in it: the source diff is empty and the packed size moved by 608 bytes. It stays
at 0.2.0 with the 0.10.0 engine until a change actually affects it.

### Added

- **French is a fourth interface and CLI language.** `🇫🇷 FR` joins the language switcher,
  `--lang fr` joins the CLI, and `RULES.fr.md` / `README.fr.md` join the docs. The
  translation is complete rather than partial: 611/611 titles, messages and remediations,
  533 UI strings and the executive report. `crates/cli/locales/fr.json` is derived from
  `ui/src/locales/fr.ts` by `npm run locales:export` like the other locales.

- **Three new locale gates.** A Turkish-leak detector (`ş ğ İ ı` cannot appear in a French
  value), a placeholder-parity check (every `{token}` set must match English), and a
  BCP-47 literal ban outside `i18n.ts`. The first two exist because a 2,472-string
  translation cannot be reviewed by eye; the third because sixteen hardcoded
  `toLocaleString('tr-TR')` calls were printing Turkish number formatting in the English
  and Japanese interfaces as well.

- **`gen_rules` now fails on a missing title.** It used to substitute the registry's
  Turkish text and print a warning while exiting 0, and `rules_doc_drift` only verified
  the title column of `RULES.md`, so a half-translated locale could silently push Turkish
  rows into `RULES.en/ja/fr.md` with CI still green. The generator now exits 1, and a new
  test scans the translated rule docs for Turkish-only letters.

- **`gtfs-analyzer --version --verbose`** prints the commit the binary was built from and
  where that information came from. Deterministic only — no wall-clock build timestamp, so
  reproducible builds are unaffected. When built from a crates.io package, where there is
  no git repository, the commit is read from `.cargo_vcs_info.json`.

- **The corpus audit records its own provenance.** Each run now writes `provenance.json`
  with the run id, attempt, ref, analyzer commit, MobilityData version, shard count and
  the SHA-256 of the corpus manifest, and archives the result bundle as an
  `audit-<run-id>` GitHub prerelease. Actions artifacts are kept for 90 days instead of 30.

- **The audit captures the R5 score card per feed.** The analyzer had been computing
  publication and quality scores for every feed in every run and the aggregator was
  discarding them, so the average score across the catalogue had never been measurable.
  It is now: overall 90.0, publication 98.1, quality 70.3 across 4,285 feeds.

### Changed

- **The CLI answers in English by default.** `--lang` defaulted to `tr`, which was not a
  translation choice but the absence of one: the pipeline's native text is Turkish and
  `LangArg::Tr` applies no dictionary. For a binary on crates.io that meant the rest of
  the world got Turkish. `--lang tr` still selects the untranslated path.

- **Observed and expected values are emitted in English.** These fields are data the
  pipeline builds at emit time, so no dictionary ever touched them; with English as the
  default they sat inside English sentences while still reading `278 bayt` or
  `1 veya 2`. 86 strings across 19 files. Rule counts are unaffected — the dedup key never
  included these fields.

- **The CLI crate is named `gtfs-analyzer`**, matching the binary it ships. On crates.io
  the package name is what users type. `[[bin]] name` is unchanged, so the built binary
  path and everything consuming it are untouched.

### Fixed

- **The browser no longer truncates large feeds.** Feeds with more than 1,000,000 rows in
  a streamed file were silently cut, and the dangling references produced by that cut were
  reported as defects of the feed. VBB showed 517,962 findings, 472,257 of them HIGH,
  against 25,369 from the CLI and 12,201 from MobilityData. Reading the whole feed also
  turned out to be six times *faster*: 18.9 s against 117 s, because the cost was in
  fabricating notices, not in reading rows. The buffered parse path had the same flaw and
  was fixed with it.
  Both are now guarded by tests that fail if the budget is reintroduced.

## [0.10.0] - 2026-08-25

### Added

- **Rust/SDK config parity is checked in the SDK CI job.** The canonical Rust known-key
  list and the typed `ValidatorConfigDelta` surface must contain the same 37 keys.

### Changed

- **Release versions are synchronized.** The Rust workspace, UI package and
  `cargo install gtfs-analyzer` now use `0.10.0`; `gtfs-sdk` is `0.2.0` and embeds the
  `0.10.0` engine.
- **GTFS-JP K2 signal naming** now uses `signal_before_kana`, making the pre-kana
  detection stage explicit in the translation path.
- **Release packages are published.** `gtfs-core`, `gtfs-config`, `gtfs-rules`,
  `gtfs-pipeline` and `gtfs-analyzer` are available on crates.io at `0.10.0`; the
  `gtfs-sdk` package is available on npm at `0.2.0`.
- **GTFS-JP documentation** now identifies the badge as v3/v4 profile support and
  documents the web, CLI and SDK profile-selection paths.

### Fixed

- **The web profile selector is applied before automatic upload validation.** Choosing
  `V3` or `V4` and then selecting a feed now commits the current settings instead of
  silently running with the previous `auto` config.

## [0.9.7] - 2026-08-20

### Added

- **Seven full-catalog corpus runs against MobilityData's Java `gtfs-validator` v8.0.1.**
  Each run re-validates all 4,271 GTFS Schedule feeds in the MobilityDatabase catalogue
  with both validators on the same machine, on the same day, over 640 parallel shards —
  the Java tool is actually executed rather than its published reports being read. Raw
  output for every run is committed under `audit-results/`.

- **`STM_061` — impossible speed between distant non-consecutive stops.** `STM_012`/`STM_014`
  compare neighbouring stops only, so a trip whose every segment looks plausible while the
  whole is physically impossible passed between them. Aggregated per (route, direction,
  stop pair).

- **`ARC_034` — a data row that repeats the header verbatim.** One structural finding instead
  of the dozens of field errors the phantom row otherwise scatters across unrelated rules.

- **`BKR_025` — malformed time in `booking_rules.txt` prior-notice fields.**

- **Three structural gates that make silent tool failure impossible.** A missing adjudication
  ledger now raises instead of returning empty; a divergence type that never consulted a
  ledger stops the run; and a rule judged as an aggregation difference must be declared in
  `AGG_RULES`.

- **`SHP_030` reports incomplete shape-distance coverage.** A shape-level Quality finding is
  emitted when a trip supplies `stop_times.shape_dist_traveled` but one or more points of the
  referenced shape lack `shapes.shape_dist_traveled`. The finding aggregates affected trips and
  preserves the fact that both GTFS fields are individually optional; it is not a Spec blocker.

- **`RTS_030` reports extended (HVT) `route_type` values.** The core GTFS Schedule Reference
  defines `route_type` as exactly `0-7`, `11`, `12` — the word *extended* does not appear in
  the field definition. Values in `100-1799` are the Google Transit/HVT convention, and
  `RTS_004` (`Spec`, CRITICAL, publication gate) accepted them silently, presenting an
  extension as core specification compliance. They are now reported by `RTS_030`
  (`Interop`, LOW), which does not block publication. `RTS_004` is unchanged for every other
  value. The class is measured, not assumed: MobilityData reports `unexpected_enum_value`
  (WARNING) for these values in **19 of the 225 corpus feeds**.

### Fixed

- **`STM_015`/`STM_016` claimed a missing time on rows that had one.** The accessor collapsed
  "field is empty" and "field is present but unparseable" into a single `None`, so a value
  written `HH:MM` counted as absent. Both rules are Spec·CRITICAL, so the wrong claim reached
  the publication gate — 101,621 findings on one feed alone. `TIME_MALFORMED` separates the
  two sentinels; `STM_034` and `STM_047` carried the same trap and were converted with it.

- **`STP_009` invented a foreign-key violation on identifiers with surrounding whitespace.**
  The lookup trimmed one side and not the other. Presence is now always tested on the trimmed
  value, identity always on the raw one.

- **`ARC_009` went silent when both calendar files were empty.** The conditional-pair
  suppression checked whether the sibling file exists rather than whether it carries data, so
  a feed with no service definition at all went unreported.

- **`TRN_011` judged field translatability in tables whose schema it does not know.** It fired
  on `directions`/`direction` whose translations are `East`, `West`, `North`, `South`.

- **The CSV tokenizer split a cell in two when a quote closed early.** Text after a closing
  quote became a new field and shifted every column after it, which made `route_id` read as
  empty and produced Spec·CRITICAL foreign-key findings. The RFC 4180 violation is still
  reported by `ARC_033`; it no longer corrupts the data behind it.

- **`ARC_034` could not see the four files K1 streams** (`stop_times`, `shapes`, `trips`,
  `calendar_dates`), so repeated headers in those files were processed as data.

- **`DQ_018` flagged three- and four-letter abbreviations as all-caps text.** 33% of its
  corpus samples were institution codes like `YMCA`, `DMV`, `CVS`. Values under five letters
  are no longer evaluated.

- **`STM_048` now preserves after-midnight notation violations as `Spec`.** A raw
  `23:59:00 → 00:xx` rollover is reported in K2 before analysis normalization, while the
  normalized `24:xx` values continue through K6 without producing a duplicate `STM_008`.
  Raw detection is independent of `service_day_start_hour`; same-row `departure_time`
  cases are reported by `STM_049`, which now uses the same `Spec/GtfsSpec` authority.

- **`FPD_006` no longer treats an empty `rider_category_id` as a default category.**
  GTFS Fares v2 defines an empty value as eligibility for any rider category, while the
  default is selected by `rider_categories.is_default_fare_category`. Exact duplicate
  `(fare_product_id, rider_category_id, fare_media_id)` rows are now reported only by
  `FPD_001`; valid fare-media variants remain silent.

- **`SHP_005` no longer accepts small decreases in `shape_dist_traveled`.** The monotonicity
  check compared `d < prev - 1e-6`, so a genuine decrease below `1e-6` was silently accepted —
  a tolerance band the specification does not define, widening the acceptance set of a critical
  `Spec` predicate. The comparison is now exact (`d < prev`). No tolerance is needed: both
  values are read straight from the producer-supplied text with no arithmetic applied, and
  decimal-to-`f64` conversion is monotone, so `d < prev` holds only when the written values
  decrease. Equal values remain a separate case and still report nothing. The remaining limit
  is representational, not a tolerance: two decimals that round to the same `f64` collapse to
  equality.

- **The phone remediation text now describes the check that actually runs.** `AGN_007` and
  `BKR_022` told the reader to *"use a phone number with at least 7 digits"*, but the shared
  predicate never counted seven digits — it asks for at least five dialable characters, at
  least one of them a digit, and no descriptive text around the number. Advice that does not
  match the measurement sends producers to fix the wrong thing. Updated in English, Turkish
  and Japanese. This changes the `remediation` field of those findings, not how many findings
  are produced.

- **Dialable vanity numbers with more than one letter group are accepted.** Following the
  earlier vanity fix, `looks_like_phone` still required the letters to form a *single* trailing
  token, so `1-800-GO-FEDEX` was reported as invalid. Letter groups may now form a contiguous
  trailing run. A run of more than one group must be all uppercase — the convention that marks
  keypad letters — so prose such as `1234 call us now` is still rejected, as is any value with
  letters at the start or in the middle (`Call 503-238-1234`, `555-1234 ext 99`) and the
  measured descriptive corpus value `80000078 (Liepājā); …`. A single letter group keeps its
  previous behaviour with no case requirement, so the change only widens the accepted set and
  cannot reject anything that was valid before. This is a `Quality` approximation, not a phone
  grammar: all-uppercase prose (`1234 CALL US NOW`) is accepted, and both `AGN_007` and
  `BKR_022` stay in `Quality`.

- **`agency_phone` and `phone_number` accept dialable vanity text.** The specification permits
  it by name — *"Dialable text (for example, TriMet's `503-238-RIDE`) is permitted, but the
  field must not contain any other descriptive text"* — and `looks_like_phone` rejected every
  value containing a letter, including that example. Letters are now allowed when they form a
  single group at the end of the value (`503-238-RIDE`, `+1 800 FLOWERS`); a letter group at
  the start or in the middle is still descriptive text and still reported (`Call 503-238-1234`,
  `555-1234 ext 99`). Affects `AGN_007` and `BKR_022`. Measured on the 239-feed corpus: **no
  feed changes behaviour**, and the two feeds where the rule currently fires keep firing.

- **`STP_022`'s rule card now states that an empty `stop_code` can be correct.** No behaviour
  change: the specification says the field *"should be left empty for locations without a code
  presented to riders"*, so the notice is a prompt to check rather than a defect. The rule is
  `Quality` and never reaches the publication gate.

- **URL fields now require a web scheme.** `looks_like_url` was `Url::parse(v).is_ok()`,
  which accepts any scheme: `mailto:`, `ftp://`, `file:///`, `javascript:alert(1)` and even
  `foo:bar` all passed validation. The specification defines the `URL` type as *"a fully
  qualified URL that includes http:// or https://"*. Affects every rule that validates a URL
  — `AGN_003`, `AGN_008`, `STP_042`, `RTS_005`, `FIN_002`, `FIN_009`, `ATR_007`, `RCT_007`,
  `BKR_020`, `BKR_021`.

  Three of those are `Critical` and `Spec`, so they gate publication. Measured across the
  239-feed corpus before changing anything: one feed carries such a value (116 rows of
  `agency_url=jrutil://invalid`), and it already produces 3.7M critical notices, so **no
  feed's publication decision changes**. Feeds using `mailto:` in a URL field will now see
  a finding where previously there was none.

### Changed

- **`BKR_002` reclassified from Spec/HIGH to Quality/MEDIUM.** The spec does not require
  `prior_notice_start_day` to be paired with `last_day`, so the rule no longer blocks
  publication.

- **`STM_061`, `TRP_024`, `SHP_024`, `FIN_007`, `FIN_014` and `FIN_018` aggregate per entity**
  rather than per occurrence, and all are now declared in `AGG_RULES`. Counts that scaled with
  timetable frequency instead of defect size — one feed reported the same stop pair 9,533
  times — now report the defect once.

- **`FPD_006` removed.** Its check was a strict subset of `FPD_007`.

- **`CAL_006` now survives lexical whitespace in weekday flags.** Whitespace-wrapped
  `0/1` values are parsed for the weekly pattern while `DQ_016` remains the raw
  whitespace evidence; trim-after invalid values still emit `CAL_002`. Dates-only
  calendar rows therefore retain their informational `CAL_006` finding, including
  the 12-service `mdb-2830` regression feed.

- **`SHP_024` no longer loses user-distance checks when stop coordinates carry lexical
  whitespace.** K2 still reports the raw whitespace quality evidence, while SHP_024 uses the
  trimmed numeric payload for geometry comparison. The 100 m bus threshold and 200 m rail
  exception remain covered, including the 139 m/166 m regression pair from `tdg-83134`.

- **`STM_014` no longer underestimates shape-projected distance.** A projected arc distance
  remains protected by the existing 4× Haversine upper-bound fallback and is now clamped to
  the Haversine lower bound. Self-near/crossing shapes therefore cannot suppress a real
  consecutive-stop bus speed finding; rail thresholds remain unchanged.

- **`STM_014` now recovers numeric stop coordinates hidden by lexical whitespace.** K2 keeps
  the strict `DQ_016` evidence, while the shared K6 coordinate helper trims only the numeric
  payload for speed and geometry analytics. Invalid or out-of-range coordinates remain
  unavailable. The pinned `mdb-510` replay recovered four analyzer speed segments.

- **`STM_008` now spans untimed intermediate stops.** K6 retains the latest known
  `departure_time` and compares each later known `arrival_time` against it, so valid
  interpolated/untimed rows no longer hide real chronology reversals. Adjacent-pair speed
  checks remain unchanged, and service-day normalization still prevents raw midnight
  rollovers from becoming duplicate `STM_008` findings.

- **Granular raw midnight findings and dependency-aware recovery.** `STM_048`/`STM_049`
  now emit a separate HIGH·Spec finding for each Trip/row violation; raw/expected times and
  the line-level remediation details are preserved. A malformed or missing required file now
  stops only the dependent K4/K5/K6 subchecks; independent checks continue. An invalid or
  unreadable `locations.geojson` cannot satisfy the conditional requirement for `stops.txt`.

- **K6 data-quality recovery is now prerequisite-aware.** Rules that infer feed state from
  calendars, stop times, routes, stops, agencies, or `feed_info.txt` run only when their source
  files are present and readable. A missing optional source remains distinct from a present but
  unreadable source, and neither unreadable calendars nor unreadable stop times are reported as
  empty data. The `feed_expiration_date30_days` parity entry is explicitly marked
  configuration-dependent because `FIN_019` matches that horizon only when
  `feed_info_expiry_warning_days=30` is selected.

- **PARTIAL reports now expose fine-grained skipped checks.** JSON
  `partial.skipped_checks` identifies the K4/K5/K6 check families and individual
  prerequisite-gated rules that did not run; `partial.skipped_stages` remains available
  for coarse stage-level metadata.

- **Malformed prerequisite fixtures now lock recovery findings.** Unreadable calendar,
  stop-time, stops, and `feed_info.txt` inputs no longer produce derived “empty data” or
  feed-expiry findings; the corresponding checks are recorded as skipped in PARTIAL output.

- **Parity ledger and documentation updated.** `trip_with_shape_dist_traveled_but_no_shape_distances`
  is now adjudicated as `SHP_030`, while `single_shape_point` is an intentional near-parity
  mapping to `SHP_006` for used shapes. FIN_019's default seven-day horizon is distinguished
  from the 30-day parity configuration; the `fast_travel_between_far_stops` rationale now
  reflects the upstream metadata inconsistency.

- **Clippy CI covers the full feature surface:** `cargo clippy --workspace --all-targets --all-features -- -D warnings`.

- **`SHP_006` one-point shape detection is now Low·Quality.** Unused one-point shapes remain
  covered only by `SHP_018`; used shapes retain `shape_id` and point-count details. This keeps
  MobilityData's `single_shape_point` signal out of the Spec class and avoids double-scoring
  orphan records that have no consumer impact.

- **#115 clarified the `fast_travel_between_far_stops` parity decision.** The MobilityData
  v8.0.1 algorithm and current source were reviewed; 20 positive feeds were classified for a
  notice that combines a 10 km cumulative-distance threshold with timing and geometry cascades,
  while the upstream page is internally inconsistent. No new Analytics rule was added;
  aliasing to `STM_012`/`STM_014` was intentionally rejected and the difference remains an
  explicit coverage gap in the parity audit.

- **`STP_034` and `STP_035` are now Low·Quality aggregate findings.** URL comparison safely
  normalizes scheme/host casing, the root path, and default ports; query, fragment, trailing
  slash, and percent-encoding differences remain distinct. Stops sharing a normalized URL are
  reported in one finding with `stop_count`, representative stop IDs, and the normalized URL.
  Positive/negative normalization and aggregation regression tests were added.

- **#118: `FIN_019` feed-info expiry horizon is now configurable.** The new
  `feed_info_expiry_warning_days` key preserves the existing seven-day default and remains
  separate from the `feed_expiry_warning_days`/`CAL_008` service-calendar horizon. FIN_019
  details show the configured horizon and days remaining; past dates are still reported only
  as `FIN_010`.

- **#91 enabled the blocking Clippy gate.** All workspace crates, test and example targets,
  and optional features pass `cargo clippy --workspace --all-targets --all-features -- -D warnings`
  in CI. Remaining mechanical lint debt was fixed, including uppercase rule codes in test names,
  which were moved to snake_case. The rule registry did not change, so regenerating the RULES
  files produces no semantic rule change.

- **Eight rules move to the `Spec` class, and the prose-provision badge drops from 99.3% to
  97.2%.** The badge numerator counted a hard specification provision as proven without ever
  checking what class the rules behind it had, so a `MUST` from the Schedule Reference could be
  backed entirely by rules this project labels `Quality` or `Interop` — someone filtering to
  `Spec`, or reading the publication view, saw nothing. A scan found **21** such provisions (the
  issue estimated 14 and said so was a lower bound). Each was resolved explicitly:
  - moved to `Spec`, because the sentence is normative and the rule measures it exactly:
    `ARC_026` (line endings), `AGN_005` (shared agency timezone), `ATR_009` (attribution targets),
    `FIN_012` (feed date order), `FRQ_011` (overlapping headways), `PTH_012` (locked platforms),
    `TFR_005` (overlapping timeframes), `TRF_017` (transfer trip belongs to route);
  - downgraded to `PARTIAL`, because the requirement binds the feed but cannot be measured at
    `Spec` strength: the two distance-unit provisions (GTFS never declares a unit, so only a
    gross ratio mismatch is detectable) and the dialable-phone provision (a documented Quality
    approximation, see above);
  - downgraded to `OUT OF SCOPE` / `META`, because the sentence does not constrain the feed at
    all: three `cemv_support` precedence sentences (they anticipate a conflict and resolve it
    for the consumer, so no feed can violate them), the `transfer_type=5` enum definition, and
    "the passenger must alight and re-board", whose subject is the passenger.

  Reclassification is safe on the publication axis: the R1 gate is `Spec ∧ CRITICAL` and
  biconditional, and none of the eight rules is CRITICAL, so no feed's publish decision changes.
  Their weight in the overall score does move to the `Spec` class (40%), and `PTH_012` leaves the
  interop report, which is built from the class rather than the view list.

  Evidence is now machine-readable in `spec-audit/provision_evidence.tsv`, and `badge_status.py`
  fails when a hard proven provision has no row there, names a rule that does not exist, or
  rests on no `Spec`-class rule at all. The prose is no longer parsed for evidence — ten ledger
  rows mention `PTH_017` as a cautionary lesson rather than as proof, which is exactly how the
  previous scan was fooled.

- **`STM_032` moves from `Quality` to `Spec`.** A duplicate `stop_sequence` inside a trip
  violates a normative requirement stated twice: the field definition — *"The values must
  increase along the trip but do not need to be consecutive"* — and the file heading,
  *"Primary key (trip_id, stop_sequence)"*. `DQ_021` already reports the same fact for other
  files as `Spec`. No new rule was added: rows are sorted by `(trip, stop_sequence)` before the
  check, so the values cannot decrease in that view and equality is the only way to violate the
  requirement — a separate "decreasing" rule would measure the empty set. The evidence ledger
  no longer cites `STM_036` for this provision; that rule measures **file order** (MobilityData
  `unsorted_stop_times`, INFO) and also fires on valid feeds whose values increase correctly.
  Severity is unchanged, so the publication gate (`Spec ∧ CRITICAL`) behaves exactly as before.

### Documentation

- **README rewritten around measured evidence**: the corpus methodology, per-feed comparisons
  regenerated from run `32344419636`, and the four ways to run the validator (browser, CLI,
  CI/CD, WASM/npm).

- **`FULL_CATALOG_RUN.md` section 5 records that a byte-identical manifest does not mean a
  byte-identical corpus.** Roughly 577 of 4,271 archives were re-published upstream between
  runs 6 and 7, so global totals mix product change with catalogue drift. Regression claims
  are made against the same-archive subset.

## [0.8.0] - 2026-08-03

> **Breaking.** Three rules are retired (`SHP_027`, `STM_057`, `AGN_001`), nine changed class or
> title, and seventeen now report a `field` where they previously reported none. Rule ids are not
> reused: the retired ones are recorded in `removed_ids`. Golden snapshots that contain the
> affected rules need re-baselining for the title changes; the `field` changes are invisible to
> the Golden shape, which aggregates per rule id.
>
> **Evidence basis, stated plainly.** Every rule added or changed here was measured against the
> 239-feed corpus by static scan and against fifteen feeds by targeted validation, including the
> eight GTFS-Flex feeds added to the corpus this cycle. A full corpus revalidation was
> deliberately deferred, so the blast-radius figures rest on scans that approximate rule
> predicates rather than run them. Two scan errors were found and corrected during the cycle,
> both from CSV header quoting; a third would not have been caught.

> **Scores move on feeds with a missing stop.** A `stop_id` used in `stop_times.txt` but absent
> from `stops.txt` was penalised twice; it is now counted once. Feeds without that error are
> unaffected. Re-baseline Golden snapshots that contain it.

### Added
- **A rule id used for two unrelated checks is now reported.** ATR_006 emitted both the
  `is_authority` enum check and the `attributions.route_id` foreign-key check, and ATR_007 did
  the same for `attribution_url` and `trip_id`; the registry describes one of each, so a feed
  with a dangling route reference received a finding titled "is_authority invalid" whose
  remediation told it to fix a route id (fixed below). Nothing could see this: the emit proof asks whether a
  rule can fire, not whether what it emits is what the rule says it is, and a second emit site
  added to an existing id was invisible to every check.

  `emit_identity.rs` scans the pipeline source and records, per rule id, the field names each
  emit site mentions. Sites that share no field at all are the signal: a rule with branches for
  a missing and an invalid value names the same field twice, while ATR_006 names
  `is_authority` in one place and `route_id` in another. Overlapping sets are ignored, which
  takes the list from 32 candidates to 12, and those twelve are adjudicated in the test's own
  documentation — nine are legitimate, two are the collision above, and STP_003 declares its
  double duty in its own title. A second check, comparing the registry title against the fields
  the emit site names, was built and discarded: it produced 47 findings, almost all noise from
  filenames in titles and neighbouring code, and caught nothing the field-set check missed.
- **The gap between what the specification requires and what we check is now measured and
  frozen in a ledger.** The two gates added before this one ask whether our findings are
  *right*; neither asks whether they are *enough*. `spec_fields.json` now carries each field's
  Type and Presence, plus the file's primary key, and those two columns are the specification's
  own vocabulary for its normative provisions: `Required` and `Conditionally Required` state
  presence, `Enum` states a domain, `Foreign ID` states referential integrity, `Unique ID`
  states uniqueness, and the format and numeric types state a shape. `Optional` and
  `Recommended` state nothing and are counted as no provision — the distinction STM_040 turned
  on. Of the 218 fields, 192 carry at least one provision, and 32 of those have no Spec notice
  anchored to them anywhere in the emit-proof corpus. `spec_coverage_ledger.txt` records them,
  so a field added by a future revision of the specification, or a gap opened by removing a
  rule, shows up as a failing test instead of going unnoticed.

  The ledger is deliberately labelled as a lower bound rather than a list of missing rules. A
  rule that checks several fields registers only the one its fixture breaks — CAL_002 validates
  all seven day columns but the fixture corrupts `monday` — and a rule that reports no field at
  all, like RTS_003 for "one of route_short_name or route_long_name", anchors nowhere. Entries
  are marked `[only: …]` when a rule does measure the field but is not classed `Spec` —
  `agency_phone` is validated by AGN_007, which is deliberately Quality — because those are not
  gaps at all but classification questions, and eleven of the thirty-two entries are of that
  kind. Entries are marked `[denetim-yok]` when the field name appears in no check stage at all,
  which is the subset that is certainly uncovered: `booking_rules.txt` `booking_url`,
  `info_url` and `phone_number`, and `fare_leg_join_rules.txt` `from_network_id` and
  `to_network_id`. `k1_parse.rs` is excluded from that search because its `known_columns` lists
  every official column by name, which would mark every field as covered.

  Three limits are stated wherever the numbers appear, because the numbers are easy to
  overstate. The measurement is a lower bound, so the honest sentence is that these fields carry
  a provision no Spec notice anchors to in the corpus, not that this many rules are missing. The
  provisions are derived from the Presence, Type and primary-key columns alone, so prose
  conditions — "only when B=1", "one of the two is required", "A and B must be given together",
  cross-file conditions, consistency within a trip, GeoJSON nesting — are outside what is
  counted, and the total is not the specification's total. And `[only: …]` proves only that a
  rule emitted on the field: `route_text_color` carries RTS_007 for hex format and RTS_008 for
  contrast, and the contrast rule is legitimate Quality work that does not satisfy the Color
  type's requirement. CI now writes the partial-coverage report to a `spec-audit-report`
  artifact on every run, since a test marked `#[ignore]` is otherwise easy to forget; it stays a
  report, not a gate.
- **A `Spec` rule must now anchor to a field the specification actually defines.** RCT_004
  validated `min_age` and `max_age`, which appear nowhere in the Schedule Reference, and its
  Spec class fed the publish gate — a misclassification no test could see. The new gate reads
  `spec-audit/spec_fields.json`, a field table generated from the reference itself by
  `spec-audit/extract_fields.py`, and checks every notice emitted by a rule whose authority is
  `GtfsSpec`: the `file` and `field` it reports must exist in that table. The anchor comes from
  the rule's own output rather than a hand-kept list, so there is nothing to keep in sync.
  Files the reference documents in prose instead of a field table — `locations.geojson` is the
  only one — are exempt by name, so an unrecognised file fails the gate rather than slipping
  through it. Verified against the tree before the RCT_004 fix: it reports `min_age`. The
  extractor parses the reference's HTML tables with a real parser, since field descriptions
  embed their own value tables and a regex silently truncated `fare_transfer_rules.txt` at
  `fare_transfer_type`.
- **A valid feed must now stay silent in the `Spec` class, and CI enforces it.**
  `crates/pipeline/tests/spec_conformance.rs` is the mirror of the emit proof: the emit proof
  asks whether every rule *can* fire, this asks whether valid data keeps quiet. Eight
  spec-conformant feeds — `stop_times` keyed by `stop_id` only, by `location_id` only, by
  `location_group_id` only, a Flex-only feed with no `stops.txt`, a negative fare amount, a
  lone `routes.network_id`, a service defined only through `calendar_dates.txt`, and a rail
  trip departing at 38:10 — must produce no `Spec` notice and no `CRITICAL` notice. Each feed
  carries a canary: the same feed with a deliberate violation must produce a named rule, so a
  fixture cannot pass green because its file was silently skipped. Three of the eight cases
  would have caught the FPD_002, STM_006 and ARC_004 defects fixed earlier today; the gate
  found two more on its first run, both recorded below.

- **LOC_008, LOC_009, LOC_010 — the required members of a `locations.geojson` feature are now
  checked.** The spec's field table marks `type`, `properties` and `geometry.coordinates` as
  Required for every feature, and none of the three was verified: a feature missing them was
  skipped in silence, so the file appeared validated while its geometry had never been read.
  A missing `coordinates` array is critical, since the zone cannot be resolved at all; the
  other two are medium. An empty `properties` object stays valid, as `stop_name` and
  `stop_desc` are optional.
- **XFL_031 — IDs must be unique across `stops.txt`, `locations.geojson` and
  `location_groups.txt`.** The spec states that `location_group_id` "must be unique across all
  `stops.stop_id`, `locations.geojson` id, and `location_groups.location_group_id` values": the
  three files share one namespace. Nothing checked it, so a feed could name a location group
  after an existing stop and leave every `stop_times.location_id` or `location_group_id`
  reference pointing at two different things. One notice per clashing ID, naming the source it
  collides with.

### Added
- **The specification's file-level provisions were never extracted, and one of them was being
  reported as a preference.** Every file section of the reference carries a `File: …` line, and
  seven of them are conditional — five `Conditionally Required`, two `Conditionally Forbidden`.
  `extract_fields.py` read only the field tables, so that whole class sat outside both ledgers.
  It now captures `presence` per file, and all seven were adjudicated by hand against the
  reference text; the result is written down in `spec-audit/FILE_LEVEL_PROVISIONS.md`, because
  the conditions are prose ("if demand-responsive zones are defined in `locations.geojson`") and
  no measurement can match them to rules automatically.

  Six of the seven were already covered, two of them in ways worth recording: `stops.txt` is
  `Conditionally Required` and `ARC_004` already exempts it when `locations.geojson` is present,
  so a pure-Flex feed is not falsely rejected; and `levels.txt` is covered indirectly but
  completely, by `LVL_006` together with the `level_id` foreign key.

  The seventh was a gap. The reference says of `feed_info.txt`: *"Required if `translations.txt`
  is provided. Recommended otherwise."* Two sentences, two classes — and both were being reported
  by `ARC_020` as a missing *recommended* file, Low·Quality. A norm was being reported as a
  preference. `ARC_031` now covers the first sentence at Kritik·Spec, following `ARC_008`, which
  is the same shape of provision; `ARC_020` keeps the second and its comment now records the
  boundary. The practical reason it is Kritik: a translation's meaning depends on
  `feed_info.feed_lang`, so without that file the default language is unknown and `TRN_007`
  cannot work at all.

  This is the mirror of the `PTH_017` error found the same day. There a recommendation was
  enforced as a norm, which can reject a valid feed; here a norm was reported as a
  recommendation, which only under-warns. Both are class-authority failures, and the asymmetry
  is worth stating rather than treating them as equivalent.

  Measured: 34 of the 239 corpus feeds ship `translations.txt` and two of those lack
  `feed_info.txt`. **No publish verdict changes** — both were already unpublishable, one of them
  carrying 42,881 blocking notices before this rule added its one.

- **A fifth gate asks the question the other four do not: is every `Spec` claim backed by a
  provision?** The coverage ledger asks whether every provision is measured. That is the cheaper
  of the two failures — a gap tells a publisher less than it could. The expensive failure is the
  opposite: asserting that the specification requires something it does not, because the R1
  publish gate is exactly `Spec ∧ Kritik` and 170 of the 266 `Spec` rules can block publication.
  Nothing measured that direction.

  `spec_claims_without_a_provision_match_ledger` reports a `Spec`-class rule anchored to a field
  on which the reference's field tables impose nothing. Its first run returned one row, and the
  row was real — see `PTH_017` below. The ledger is empty now, and its header states the two
  ways it is a lower bound, mirroring the coverage side: rules emitting `field: None` are
  invisible, and so is a rule that enforces the *wrong* provision on a field that has one.

### Changed
- **`PTH_017` asserted a recommendation as a requirement, and mislabelled a type error while
  doing it.** The rule carried two facts: `max_slope` not being a number, and `max_slope` being
  used with a `pathway_mode` other than 1 or 3. The first is a real specification claim — the
  field is typed `Float`. The second is not: the reference says this field *"**should** only be
  used with walkways and moving sidewalks"*, and its Presence column is a plain `Optional`. That
  document expresses its actual prohibitions by writing `Conditionally Forbidden` in the Presence
  column, which it does for 14 fields; here it deliberately did not.

  The context branch becomes `PTH_028`, **Quality** — the same judgement as `STM_040` and
  `AGN_007`. `PTH_017` keeps the type check and is retitled accordingly: a feed with
  `max_slope = abc` used to receive a finding titled "invalid context", which is the same
  mislabelling fixed in `ATR_006` this week.
- **`RTS_028` and `TRP_019` become `Spec`.** Both enforce conditions the reference states in its
  field tables — *"Any value other than 1 or empty is Forbidden if
  `stop_times.start/end_pickup_drop_off_window` are defined for any trip of this route"* and
  *"Required if the trip has a continuous pickup or drop-off behavior"* — while being classed
  Interop and Quality respectively.

  `RTS_028`'s class was a deliberate earlier decision, recorded when the rule was written: it was
  made Interop because MobilityData has a matching notice. That reasoning conflated two things.
  Parity determines the rule's *shape* — one notice for two fields, which stays — but not its
  class, and the same note left the `stop_times` side of the identical provision as `Spec`
  because MobilityData happened not to cover it. One provision, two classes, split by what
  another tool reports rather than by what the specification says. The authority is the
  specification; the parity is recorded on the card. The earlier decision note is updated rather
  than quietly overwritten.

- **`stop_access` had an unchecked prohibition and accepted a value the specification does not
  define.** Reading the reference for the four fields whose provision looked unclassified turned
  one of them into two plain defects rather than a classification question.

  The reference states a condition that nothing enforced: *"Forbidden for locations which are
  stations (`location_type=1`), entrances (2), generic nodes (3) or boarding areas (4). Forbidden
  if `parent_station` is empty."* `STP_026` checks only the enum and `STP_027` is a separate
  quality heuristic. `STP_043` now covers it — a rule of its own, because an enum error and a
  context prohibition are different facts and merging them is the mislabelling fixed in
  `ATR_006`.

  And `STP_026` accepted `0`, `1` or `2` while the reference defines only `0` and `1`, with no
  comment explaining the third. A `stop_access=2` passed silently. Narrowed.

  No corpus feed is affected either way.

- **291 of the 302 measurable provisions become 296, by exercising fixtures that only ever tested
  one branch.** Five of the eleven unproven provisions were not gaps in the rules but gaps in
  what the fixtures triggered: `BKR_023` breaks one of its four integer fields, `TFR_007` one of
  its two directions, `STM_039` one of its two windows. Each fixture now exercises every branch,
  and the dedup level is why one row was never enough — the lesson `CAL_002` taught first.
  `STM_047` also now names both time fields: the reference writes "Required for timepoint=1" for
  `arrival_time` and `departure_time` alike, and the notice named only the first.

  Six remain, and they are two different problems. Two — `FLJ_003` and `FLJ_004` — are a limit of
  the measurement itself: one rule genuinely implements both the conditional presence and the
  foreign key, and counting rules per field cannot express that. Closing them needs rules to
  declare which provision they implement, which is a schema change, not a fixture.

  The other four are a classification question rather than a coverage one. The reference marks
  `routes.continuous_pickup`/`continuous_drop_off` and `stops.stop_access` *Conditionally
  Forbidden* and `trips.shape_id` *Conditionally Required*, and the rules that enforce those
  conditions are `RTS_028` (Interop), `STP_027` and `TRP_019` (Quality). If the provision is
  normative the rule should be `Spec`; that is the same judgement made for `ARC_020` this week,
  and it is left open deliberately rather than changed in passing.

- **The specification requires `agency_id` in `fare_attributes.txt` too, and only `routes.txt`
  was checked.** The reference attaches the same clause to both — *"Required if multiple agencies
  are defined in agency.txt"* — and `AGN_011` enforced it for routes alone. It now covers both
  files, one rule, as `DQ_021` does for primary keys: the fact is identical and the notice's
  `file` distinguishes them.

  One corpus feed is affected and it was already unpublishable. A second looked affected and was
  not: its `fare_attributes.txt` header reads `" agency_id"` with a leading space, which the
  pipeline normalises and a naive scan does not. That is the second time in a day a cheap static
  scan produced a false alarm from header quoting or spacing, so the technique now carries a
  written caveat.

- **`STM_041` named the wrong field when the conflict involved a location group.** The rule
  catches `stop_id` used together with `location_id` or `location_group_id`, and always reported
  `field: location_id` — so a feed whose conflict was with a location group was pointed at a
  field it had not set. It now names all three with the pipe convention and reports whichever
  location field is actually populated.

- **Twelve places where a value that is not a number produced no finding at all.** The pattern
  `Err(_) => None` sat at twelve parse sites in K2, and eleven had the field's own rule
  immediately beside them — so `location_type = 9` drew `STP_008` while `location_type = abc`
  disappeared, along with the value. The same pattern had been fixed individually five times this
  week (`STM_058`, `PTH_027`, `RTS_029`, `TRP_034`) before it was recognised as one pattern.

  Nine sites reuse the neighbouring rule unchanged, because those rules say "invalid" and a
  non-numeric value is invalid for that field. Three could not:

  `STM_030` and `SHP_021` said "negative", and a value that is not a number is not negative.
  Both are retitled to name the type violation they now cover — the same judgement made for
  `PTH_017`.

  The four `booking_rules` integer fields needed a rule of their own, `BKR_023`. Reusing
  `BKR_001`/`BKR_002`/`BKR_005` was the obvious move and it was wrong: those are *context* rules
  ("valid only with booking_type=1"), so a malformed number would have been reported under a
  title about booking types — the mislabelling fixed in `ATR_006` this week, about to be
  reintroduced. The emit-identity gate caught the attempt, which is what it exists for.

  Measured across the corpus: no new findings anywhere. One feed carries NUL bytes in
  `shapes.txt`, but that file is rejected earlier and never reaches `SHP_021`.

- **The atom-level blind spot shrank from 62 fields to 13, by correcting the measurement rather
  than the rules.** A field carrying two provisions but anchored by one rule was reported as
  partially covered, and 46 of the 62 were `presence:required` plus a type — where the presence
  is enforced by `ARC_025`, which anchors the column it reports. Since that rule's list is now
  locked to the specification, membership in it *is* proof the provision is checked; the report
  counts it. One more closed by strengthening `STM_058`'s fixture to break both window fields
  rather than one, the same dedup lesson `CAL_002` taught.

  The remaining thirteen are triaged in the report itself, in three kinds: measurement blindness
  where one rule genuinely covers both atoms (`FLJ_003`/`FLJ_004`, `STM_058`↔`STM_039`); a second
  rule covering the provision without anchoring the field (`RTS_028` for the continuous-pickup
  prohibition, `STP_027` for `stop_access`); and seven that need the specification text read
  before anyone can say whether they are gaps. That reading is the remaining work, and it is
  named rather than implied.

  Worth stating plainly: this makes the tooling more honest, not the validator more capable. The
  original framing — declare, per rule, which provision it implements, across all 563 — turned
  out to be the wrong shape for the problem.

- **The required-column list is now locked to the specification.** `ARC_025`'s list is
  maintained by hand and the rule is Kritik·Spec, so a wrong entry rejects a valid feed and a
  missing one leaves a provision unenforced — both happened in the same file. A test now compares
  the list against `spec_fields.json`, naming which direction each disagreement goes and what it
  costs. It was verified by breaking it: re-adding `from_stop_id` fails the build with exactly
  the message a future maintainer needs.

- **`ARC_025` required `transfers.from_stop_id`, which the specification makes conditional.** The
  rule reports a required column missing from a header, at Kritik·Spec, so it blocks publication.
  Its list of required columns is maintained by hand, and comparing it against the reference
  found three disagreements in one place. `from_stop_id` and `to_stop_id` are *Conditionally*
  Required — *"Required if transfer_type is empty, 0, 1, 2, or 3. Optional if transfer_type is 4
  or 5"* — and 4 and 5 are the in-seat transfers that use `from_trip_id`/`to_trip_id` instead. A
  valid feed carrying only those was being rejected. Meanwhile `transfer_type`, which the
  reference makes unconditionally Required, was absent from the list and therefore unenforced.

  Also added: `route_networks.txt` (both fields Required, the file only became known this week)
  and `attributions.organization_name`, whose list was empty.

  No corpus feed is affected in either direction — the false positive is latent, which is why
  nothing caught it. It would have surfaced the first time someone validated a trip-to-trip
  transfers file.

- **`AGN_001` is removed: it could never fire.** The rule claimed to report a missing
  `agency.txt`, was classed Kritik·Spec, had a card and three locale entries — and emitted
  nothing, by any path. Not a notice, not a fatal code. Its id appeared in no production code;
  only in the registry and in one unit test that used it as a dummy value. A missing
  `agency.txt` is reported by `ARC_004` as `FatalCode::NoRequiredFiles`, and always was.

  It was kept deliberately, to document parity with MobilityData's `missing_required_file`.
  That purpose is legitimate; the place was not. A sentence in `ARC_004`'s card documents the
  parity without inventing a rule, and the cost of the invention was concrete: being Kritik·Spec,
  it inflated every count of Spec rules and R1 blockers by one — including the numbers used to
  reason about the publish gate this week. Three independent mechanisms had been reporting it
  for months: `emit_coverage`'s dynamic allowlist, `emit_proof`'s allowlist, and `sync_cards`
  printing "AGN_001: could not resolve" on every run.

  563 rules. The id is retired and recorded in `removed_ids`, so it cannot be reused.

- **`FatalCode::NoRequiredFiles` had no test.** Auditing the emit-proof allowlist — the rules
  exempted from having to prove they can fire — showed that an exemption is only as good as the
  proof it points at. `ARC_001` and `ARC_029` name real tests. `ARC_004` said it was
  "structurally unprovable in this harness", which is true, and implied the proof lived
  elsewhere; it did not. The fatal path a feed takes when a required file is missing was
  untested. It now has `arc004_missing_required_file_returns_fatal_no_required_files`, and the
  allowlist records where each exemption's proof lives so the next reader can check.

- **Six more rules name their fields, and the remaining thirty are adjudicated and frozen.**
  Working through the Entity/Row-level rules that always emitted `field: None` separated them
  into two kinds. Six were describing a violation of specific fields and now name them:
  `ATR_009` (`agency_id|route_id|trip_id`), `CAL_006` and `CAL_018` (all seven day columns),
  `FRL_007` (`route_id|origin_id|destination_id|contains_id`), `GEO_020`
  (`shape_pt_lat|shape_pt_lon`) and `PTH_011` (`from_stop_id|to_stop_id`).

  The other thirty are correct as they are, for three distinct reasons now written down in the
  gate itself. Most report a **derived fact** — "a stop no trip serves" is not a wrong value in
  `stops.txt`, it comes from a relationship with `stop_times`, and naming a field would send the
  reader to the wrong place. `ARC_012` and `ARC_018` describe the **shape of a row** rather than
  any field. `RCT_006` is **cross-file**: its violation lives in
  `rider_categories.is_default_fare_category` while the notice points at `fare_products.txt`, so
  naming the field would fail the anchor gate, correctly.

  The report becomes a gate: `field_none_emitters_match_ledger`, thirty entries. A new row now
  fails the build and asks the question that matters — is this a derived fact, or a violation of
  specific fields that should use the pipe convention?

- **Eight more rules name the fields their finding is about.** Measuring the blind spot both
  specification ledgers share turned up 91 rules that always emit `field: None`; 47 are file- or
  feed-level, where naming a single field would be wrong, and of the rest ten were `Spec` class —
  invisible to both gates while being able to block publication. Eight now use the pipe
  convention: `ATR_003` (`is_producer|is_operator|is_authority`), `PTH_016`
  (`pathway_mode|is_bidirectional`), `TRF_012`, `TRF_016`, `TRN_005`, `TRN_006`, `TRN_009`
  (`record_id|field_value`) and `TRN_013`. Several already wrote the field names into
  `observed_value` — `PTH_016` reported "pathway_mode=7, is_bidirectional=1" — so the
  information was there and simply not in the column that shows it.

  **Two are deliberately left as `None`.** `ARC_012` reports an inconsistent column count, which
  is a property of the row's shape rather than of any field. `RCT_006` reports a
  `fare_product_id` bound to more than one default rider category; the offending value lives in
  `rider_categories.is_default_fare_category` while the notice points at `fare_products.txt`, and
  writing a field that does not belong to the named file would fail the anchor gate — correctly.

  One caveat worth recording: a broad anchor makes the coverage ledger less sensitive, since a
  field counts as covered once any `Spec` rule names it. `TRN_005` now anchors six fields it
  does not individually check. That is the atom-blindness already documented in the ledger
  header, slightly widened in exchange for findings that say which fields they are about.
- **`RTS_003` now names the two fields it is about.** A route with neither `route_short_name`
  nor `route_long_name` is a Kritik finding that keeps the feed from being published, and the
  "Field" column of the R2 report was blank for it, because the notice carried `field: None`.
  It now carries `route_short_name|route_long_name` — the pipe convention the codebase already
  uses in 32 places for a notice about two fields jointly (`stop_lat|stop_lon`,
  `start_date|end_date`, `from_stop_id|to_stop_id`). Naming only one of them would have been
  wrong: the provision is that *both* are empty.

  This is a visible output change — Golden snapshots gain a value where the field column was
  empty — but not a behavioural one: `field` is consumed only inside per-rule sort and dedup
  keys, and a constant value shifts nothing relative to anything.

  It also closes the last two lines of the coverage ledger, though that was the side effect
  rather than the reason. Had the ledger been the only argument, the rule should have been left
  alone; a measurement is not a reason to change production output.

### Added
- **`trips.safe_duration_offset` was read as an unsigned integer, and the specification types it
  `Float`.** A valid fractional offset — `12.5` seconds — failed to parse and was discarded
  without a word, along with any parse failure on `safe_duration_factor`, both dropped by
  `.ok().flatten()`. That is the fourth instance of the same swallow found in two days, after the
  Flex windows, `stair_count` and `route_sort_order`; at four it is the idiom that needs
  attention, not the fields. Both now parse as `f64` and report failures as `TRP_034`.

  This one was found by the measurement rather than by reading. `provision_atoms` now derives an
  atom from the plain scalar types `Float` and `Integer`, which impose parseability even though
  they impose no range. `Text`, `ID` and `Text or URL or Email or Phone number` deliberately
  derive nothing — the reference lets those be any string, so there is no checkable provision,
  the same reasoning that removed the invented `Phone number` atom. Making the measurement finer
  immediately opened two ledger lines that had been invisible, which is the measurement working.

- **The specification-coverage ledger is empty.** It opened at 32 lines and closes at zero, which
  means every normative provision derivable from the reference's field tables now has a `Spec`
  notice anchored to it in the emit-proof corpus. The claim is deliberately narrow, and the
  ledger header says so where the number is read: prose conditions, cross-file conditions,
  within-trip consistency and GeoJSON structure remain outside what this measurement can see.

  The last six lines to close were never gaps at all, and finding that out took correcting the
  measurement rather than the rules. `CAL_002` checks all seven `calendar.txt` day columns, but
  its fixture only broke `monday`, so six columns looked unanchored. Breaking all seven in one
  row was not enough either — the rule dedups at `Entity` level on `service_id`, so a single
  service yields a single notice no matter how many days are wrong. The fixture now uses seven
  services, one broken day each.
- **`fare_leg_join_rules.txt` is now a file the validator knows about** (issue #59). It is part
  of Fares v2, and the pipeline had never heard of it: absent from `KNOWN_FILES`, so a feed
  shipping it was told it had an unknown file; absent from `required_fields` and
  `known_columns`, so its columns were unknown columns; no parser, no rules. The UI's file map
  meanwhile already drew the node and its edge to `networks.txt` — that inconsistency is
  resolved by the pipeline catching up rather than the UI being trimmed.

  A new `FLJ` group covers all four fields, one rule each, checking presence and resolution
  together as `NET_002`/`NET_003` do. The two halves of the file behave differently and the
  specification is explicit about both:

  - `from_network_id` and `to_network_id` are unconditionally Required and resolve against the
    **union** — *"referencing routes.network_id **or** networks.network_id"*. This is the
    opposite of `NET_002`, which must resolve against `networks.txt` alone; the difference is in
    the specification text, not a preference.
  - `from_stop_id` and `to_stop_id` are **mutually** conditional — *"Required if to_stop_id is
    defined. Optional otherwise."* and its mirror — so one filled and the other empty is a
    violation, while both empty is explicitly valid. The target must also be a stop
    (`location_type` 0 or empty) or a station (`location_type=1`); entrances, nodes and boarding
    areas are not.

  The file's primary key is all four fields together, so `DQ_021` gains it alongside the other
  composite keys. A blank value is part of the key rather than an absence, since the
  specification treats a blank predicate field as "ignored for matching" rather than missing.

  **These four rules have no real-data evidence.** No feed in the 239-feed corpus ships the
  file, so unlike the `booking_rules.txt` batch they rest on unit fixtures alone. Worth
  recording rather than glossing: a feed that does ship it will be the first real exercise.

  The coverage ledger drops from 12 open lines to **8**, and all eight that remain are known
  measurement artifacts rather than gaps — the six `calendar.txt` day columns that `CAL_002`
  does check, and `routes.route_short_name`/`route_long_name` that `RTS_003` checks but emits
  with `field=None`.
- **The three contact fields of `booking_rules.txt` were declared but never read** (issue #60).
  `booking_url`, `info_url` and `phone_number` were listed in `known_columns`, so a feed
  carrying them drew no "unknown column" warning, and no validation stage looked at the values —
  in a file whose entire purpose is telling riders how to book. `BKR_020` and `BKR_021` check the
  two URLs, `BKR_022` the phone number.

  `booking_url` is Medium while `info_url` is Low: the first is where the rider actually books,
  the second is supplementary. `BKR_022` is **Quality, not Spec**, following `AGN_007` — the
  specification's `Phone number` type prescribes no grammar (its definition is "A phone number"),
  so a strict check would reject valid international formats; the rule only asks whether enough
  digits are present.

  Better evidence than the previous batch: all eight Flex feeds in the corpus populate these
  fields — 23 booking rules with contact details between them — and none is malformed. The rules
  are exercised by real data and stay correctly silent, rather than being silent because the
  field is absent everywhere.

  The coverage ledger drops from 14 open lines to 12. Two, not three: the issue predates the
  removal of the invented `Phone number` format atom, so `phone_number` was never a ledger line.
- **`route_networks.txt` was parsed but never validated** — the file had no rules at all. Both of
  its fields are `Required` and both are foreign keys, so a row pointing at a route or a network
  that does not exist passed silently, and the route dropped out of its network without a word;
  fare rules then do not apply to it. `NET_002` covers `network_id`, `NET_003` covers `route_id`,
  each checking presence and resolution together, since an empty value is also a value that does
  not resolve.

  `network_id` is resolved against `networks.txt` **only**, not against `EntityMap::network_ids` —
  that set also contains ids contributed by `routes.network_id` and by `route_networks.txt`'s own
  rows (`FLG_002` wants the full set), so checking against it would be circular and could never
  fire. The specification is explicit: *Foreign ID referencing `networks.network_id`*.

  The file's primary key is `route_id`, and the reference states the consequence directly — *"A
  route_id can only be defined in one network_id"* — so `DQ_021` gains `route_networks.txt`
  alongside the `attributions.txt` entry above.
- **Four remaining provisions from issue #61**, closing the ledger lines that the issue's body
  never described. `RCT_007` gives `rider_categories.eligibility_url` the URL format check every
  sibling URL field already had. `RTS_029` covers `routes.route_sort_order`, typed `Non-negative
  integer`, whose parse failure was being dropped silently — the third instance of that same
  swallow found today, after the Flex windows and `stair_count`. `TRN_015` closes the last of the
  three provisions the specification attaches to `translations.field_value`: two were already
  covered (`TRN_013` for `feed_info`, `TRN_009` for use alongside `record_id`), and the missing
  one was *"Required if record_id is empty"* — with both empty, a translation row never says
  which record it translates and can never be applied.

  `TRN_015` is deliberately narrow, and measuring showed why. In its first form it fired
  **101,872 times on one corpus feed**, an Israeli dataset still using the legacy Google
  `trans_id,lang,translation` layout, which has none of the specification's columns. Those rows
  already draw `TRN_001`, `TRN_002`, `TRN_003`, `TRN_006` and `TRN_011` — saying the same thing a
  sixth time is noise, not coverage. The rule now stays silent when `table_name` is not a
  supported table, since `TRN_001` already rejects the row and the question "which record does
  this translate" no longer means anything. Across the corpus it now matches nothing.

  Scanned across all 239 corpus feeds, none of the five new rules matches a single row.

  **Issue #61 is fully closed:** the coverage ledger drops from 19 open lines to 14.
- **Three more provisions from issue #61 are now checked**, and one of them needed no new rule.

  `attributions.attribution_id` is typed `Unique ID` and is the file's primary key, but nothing
  checked that two attributions do not share one — `ATR_001` reports the field being *absent*,
  which is a project choice since the field is Optional. `DQ_021` already enforces single-field
  primary keys for `stops.txt`, `routes.txt` and `trips.txt`, so `attributions.txt` joins that
  list rather than getting a rule of its own.

  `PTH_027` covers `pathways.stair_count`, typed `Non-null integer`. Zero is the one value the
  type excludes, and the specification says why: a positive count means the rider walks up from
  `from_stop_id` to `to_stop_id`, a negative one that they walk down, and zero says neither. The
  same rule catches a value that is not an integer at all — that error was being dropped
  silently, the same swallow as the Flex windows above.

  `STP_042` covers `stops.stop_url`, typed `URL`. Every sibling field already had a format rule
  — `agency_url`, `agency_fare_url`, `route_url`, `feed_publisher_url`, `attribution_url` — while
  `stop_url` had only `STP_034`/`STP_035`, which report that it duplicates another URL and say
  nothing about its shape.

  All three are guards rather than new noise: scanned across the 239 corpus feeds, none of them
  matches a single row, so no score moves. The evidence for `PTH_027` is thin by nature — only
  six corpus feeds ship `pathways.txt` at all.

  The coverage ledger drops from 22 open lines to 19.

### Fixed
- **A malformed Flex booking window produced no finding at all** (`STM_058`, issue #61).
  `start_pickup_drop_off_window` and `end_pickup_drop_off_window` are typed `Time`, and they
  were parsed with the same helper as `arrival_time` — but where `arrival_time` turns a parse
  failure into `STM_003`, these two discarded it with `.ok().flatten()`. The consequence was
  worse than a missing check: the value was gone, so `STM_038` had nothing left to compare,
  and the row still counted as having a window for the presence rules. A feed carrying
  `start_pickup_drop_off_window = 9am` therefore validated silently while nobody could book
  the trip.

  One rule covers both fields rather than two mirroring `STM_003`/`STM_004`. The fact is
  single — a `Time` field that does not parse — and the notice names the field, so nothing is
  mislabelled; the identity ledger records the adjudication. It blocks `STM_038`, since
  "start is after end" is derived and misleading when the format is broken in the first place.

  Verified against the eight real Flex feeds now available: **zero firings, and not one of the
  eight changed** — including the Swiss national feed, where all 104 window-bearing rows parse
  cleanly. The rule is a guard, not a new source of noise. This closes the
  `stop_times.txt:start_pickup_drop_off_window` line of the coverage ledger (23 open lines
  become 22) and the first of the nine provisions in issue #61.
- **Every stop in a demand-responsive feed was reported as unused.** STP_020 built its set of
  served stops from `stop_times.stop_id` alone. A GTFS-Flex feed reaches its stops through
  `location_group_id` instead, leaving `stop_id` empty on those rows, so the rule saw a
  `stops.txt` full of stops that no trip touches. Measured on the Swiss national Flex feed:
  **1259 of 1259 stops flagged, 85% of everything the validator said about that feed.** Stops
  that belong to a location group now count as served.

  The fix is narrow by construction, and that was verified rather than assumed: across the
  seven other Flex feeds, all of which ship an empty `location_groups.txt`, the STP_020 counts
  are unchanged (23, 17, 2, 2, 1, 1, 1) — no genuine finding was lost. Note the deliberate
  tolerance: group membership shows a stop *can* be served; whether a trip actually uses that
  group is not asked.
- **LOC_006 measured a bounding box and called it an area.** Flex service zones follow
  administrative boundaries and are rarely convex, so the box systematically overstates them —
  by 1.4x to 5.6x across the eight feeds measured. Three of the rule's seven firings existed
  only because of that inflation (Columbia County twice, and Pueblo at 954 km² against a real
  245 km²); those feeds are now silent, and the areas the rule reports are real ones. The area
  comes from a shoelace sum in an equirectangular projection, with inner rings subtracted from
  the outer ring, which the box could not do either.

  What the fix does *not* settle is the 500 km² threshold. Of the four firings that survive on
  real area, at least one is provably legitimate: the Dolores County zone measures 2751 km²
  against the county's actual 2696 km², so the polygon is the county. Rural demand-responsive
  service is county-scale, and the threshold is calibrated for urban zones; the rule's own card
  now says so where the number is read.
- **A dangling `route_id` in `attributions.txt` was reported as an invalid `is_authority`.** The
  identity check added above found two rule ids doing double duty, and this is what a user saw
  because of it: ATR_006 carried both the `is_authority` enum check in K2 and the
  `attributions.route_id` foreign-key check in K4, so a broken route reference produced a
  finding titled "is_authority invalid" — and ATR_007 did the same for `attribution_url` and
  `trip_id`. The two foreign-key paths move to **ATR_011** (`route_id`) and **ATR_012**
  (`trip_id`), leaving ATR_006 and ATR_007 measuring one fact each.

  The new rules are Low·Spec, matching **ATR_010**, which has checked the third reference
  field of the same file, `agency_id`, at that severity all along; the old Kritik came from the
  enum and URL rules whose weight the foreign-key paths happened to share, not from a judgement
  about dangling references. No publish gate is lost: **XFL_015** (Kritik, `VS_K`) summarises
  all three reference fields at feed level, so a feed with a broken attribution reference still
  fails R1 exactly as before — which is already how `agency_id` behaves.

  Two residues of the same history were fixed alongside: the remediation text for ATR_005
  (`is_operator` invalid) told users to "use a valid agency_id" — that check moved to ATR_010
  long ago and the text never followed — and ATR_006's told them to use a valid `route_id`.
  Both now describe the enum they actually check. `RTS_001`'s `blocks` list and the K4 section
  comment, which still named ATR_005-007, were updated to match.

  This closes two lines of the specification-coverage ledger: `attributions.txt:route_id` and
  `:trip_id` were listed as foreign-key provisions with no Spec anchor, because the rules that
  checked them were anchored to a different field. 25 open lines become 23.
- **The zip guard's compression-ratio cap had less headroom than its own comment claimed.** It
  was calibrated in July against a 419 MB aggregate feed whose worst entry compressed 17.8:1,
  leaving what the code described as 4.5x of margin. A calibration run over the Entur feed
  measured `calendar_dates.txt` at **32.8:1** — that file compresses extremely well, since it
  repeats dates and service ids — which is above the 16 MiB ratio floor and therefore subject to
  the check. Entur passed, but on 2.4x of margin rather than 4.5x, and a legitimate feed with a
  more repetitive calendar would have been rejected outright with a fatal ARC_029, the harshest
  false positive the validator can produce. The cap moves from 80 to 100, which keeps roughly
  3x of headroom over the worst measured feed while staying an order of magnitude below the
  ~1032:1 ceiling a single DEFLATE stream can reach; the absolute entry and total caps bound the
  damage regardless of ratio. The comment now records Entur as the calibration basis.
- **`rule_priority` is a `fare_leg_rules.txt` field, and K1 accepted it in
  `fare_transfer_rules.txt` too.** The spec defines it only for fare leg rules, where FLG_007
  validates it; the transfer rules table does not list it. Because K1 held it among the known
  columns of both files, a producer that put the column in the wrong file got no ARC_017 and no
  hint that nothing would ever read it. Found by the new field-anchor gate while cross-checking
  the generated spec table against the parser's own column lists.
- **DQ_021 now checks composite primary keys.** It looked only for repeated `stop_id`,
  `route_id` and `trip_id`, so the Fares v2 and Flex files — where most keys are composite —
  could repeat a key freely. Duplicates are now detected on the six-field key of
  `fare_leg_rules.txt`, the five-field key of `fare_transfer_rules.txt`, `location_group_id` in
  `location_groups.txt`, and the whole row in `location_group_stops.txt`, whose key the spec
  writes as `(*)`. Field lists are taken verbatim from the specification, and a blank value
  counts as part of the key, as the spec treats blanks as meaningful.
- **XFL_019 missed the networks.txt half of its rule.** The spec forbids `routes.network_id`
  when *either* `route_networks.txt` or `networks.txt` exists; only the first was checked, so a
  feed defining networks twice through `networks.txt` went unreported. Both files now trigger
  it, and the message names the one that clashed. Using `routes.network_id` with neither file
  present remains valid.
- **rider_categories: `eligibility_url` was read under a name that does not exist.** The parser
  looked for `rider_category_eligibility_url`, which appears nowhere in the spec, so every valid
  `eligibility_url` value was silently dropped. K1 already knew the correct name, so the two
  stages disagreed. The field is now read and stored under its official name.
- **RCT_004 is no longer a Spec rule.** `min_age` and `max_age` are not part of
  `rider_categories.txt`; the official file carries only `rider_category_id`,
  `rider_category_name`, `is_default_fare_category` and `eligibility_url`. Some producers emit
  the two age fields as an extension and reading them is harmless — treating them as a
  specification violation was not, since the Spec class feeds the publish-score gate. The rule
  keeps its checks but moves to Quality, with its authority set to ProjectQuality.
- **Valid GTFS-Flex stop_times rows were reported as broken.** The spec lets a row identify its
  location with `stop_id`, `location_group_id` or `location_id`, requiring `stop_id` only when
  the other two are absent. K1 required `stop_id` unconditionally, listed none of the six
  official Flex columns as known, and STM_006 fired on every empty `stop_id` — while the K2
  parser had been reading those columns all along, so the two stages disagreed about the same
  row. A correct Flex feed collected ARC_017, ARC_025 and STM_006 on data the spec endorses.
  All three now follow the conditional rule.
- **FPD_002 no longer rejects negative fare amounts.** The spec says of
  `fare_products.amount`: "May be negative to represent transfer discounts. May be zero to
  represent a fare product that is free." Every negative value was reported as a critical Spec
  error, so a feed modelling transfer discounts correctly lost publish score for valid data.
  The rule now checks only that the field is present and numeric.
- **A Flex-only feed could not be opened at all.** `stops.txt` sat in the unconditional required
  list, so a feed that defines its service through `locations.geojson` zones — which the spec
  explicitly allows, calling `stops.txt` "Optional if demand-responsive zones are defined in
  locations.geojson" — was rejected with a fatal ARC_004 and produced no findings whatsoever.
  The requirement is now conditional. A feed carrying neither `stops.txt` nor `locations.geojson`
  is still fatal, since nothing then says where service is provided.

### Changed
- **XFL_019 pointed at the wrong file.** The rule reports that `routes.network_id` is used while
  `networks.txt` or `route_networks.txt` also exists, which the spec forbids. It anchored the
  finding to the network file — the one that is perfectly legal — rather than to the column that
  must go, sending anyone who follows the report to the wrong place. The message already named
  the conflicting file, so nothing is lost by anchoring where the fix belongs. The coverage
  ledger had recorded the consequence without anyone noticing: `routes.txt:network_id` looked
  unchecked, and `route_networks.txt:network_id` looked checked. Correcting the anchor swapped
  both, which is how the second one turned out to be a genuine gap — nothing validates
  `route_networks.txt` at all, although its rows are parsed.
- **AGN_012, RTS_024 and TRN_008 were classed as quality problems, not specification errors.**
  Adjudicating every ledger entry whose field is measured only by a non-Spec rule turned up
  three of the same kind as RTS_007. `AGN_012` and `RTS_024` check that `cemv_support` holds one
  of the enumerated values, and the reference defines `Enum` as "an option from a set of
  predefined constants defined in the Description column", so a value outside the set violates
  the specification. Both keep low severity, matching RTS_013 and TRP_006. `TRN_008` reports an
  empty `translation`, a field the reference marks Required; an empty required value is a
  missing required value, which this project has always treated as critical and Spec —
  FIN_001, ATR_002 and LVL_007 all do. TRN_008 therefore becomes critical and Spec, **which
  makes it a publish blocker**, since the publish gate takes exactly the critical Spec findings.
  The file being optional does not soften it: `attributions.txt` and `levels.txt` are optional
  too.

  Two of the ten entries needed no rule change at all. `route_short_name` and `route_long_name`
  appeared uncovered only because RTS_003, which is critical and Spec, enforces their mutual
  requirement while reporting no field name — precisely the lower-bound artefact the ledger
  header warns about.
- **The coverage measurement no longer invents a provision for phone numbers.** It counted
  `Phone number` as a format constraint, but the reference defines that type in full as "A
  phone number", with no grammar to violate. Three entries — `agency_phone`,
  `attributions.attribution_phone` and `booking_rules.phone_number` — were listed as
  uncovered provisions that do not exist, and AGN_007 was being implicitly blamed for being
  Quality when Quality is the right class for it. The ledger drops from 31 entries to 25.
- **RTS_007 is a specification error, like its twin RTS_006.** Both rules check that a colour
  is a six-digit hex value, with the same helper and the same handling of an empty value, but
  `route_color` was classed Spec at medium severity and `route_text_color` Quality at low. The
  reference types both fields as `Color` and defines the type normatively: "A color encoded as
  a six-digit hexadecimal number … the leading '#' must not be included". A field being
  Optional does not make its type advisory — if a value is given, the format is required. There
  was no substantive reason for the split, so RTS_007 becomes medium severity and Spec, with
  its authority set to `GtfsSpec`. The contrast requirement is a separate matter and the
  reference words it with "should", so RTS_008 stays Quality, which is correct.
  This is what the coverage ledger is for: `routes.txt:route_text_color` was listed there as
  carrying a provision with no Spec rule anchored, and closing the gap removed the line.
- **STM_040 is no longer a specification error.** The rule reports a Flex row that defines a
  pickup or drop-off window without either booking rule ID. The 27 April 2026 Schedule
  Reference marks both fields **Optional**, and only adds "Recommended when `pickup_type=2`".
  A recommendation is not a norm, so a valid Flex feed was losing the publish gate, which is
  exactly `Spec ∧ CRITICAL`. The check is unchanged and moves to Quality at medium severity,
  with its authority set to `ProjectQuality`: the trigger it uses — any window present and both
  IDs blank — is the project's own tightening, not the spec's conditional wording. Narrowing it
  to `pickup_type=2` / `drop_off_type=2` is recorded on the card as separate work.
- **Validation output is now byte-identical across runs.** The July 27 work fixed the part
  that changed *content* — which finding survived deduplication — but the serialized JSON still
  differed run to run, because `Notice.details`, the thirteen `NameIndex` lookups and
  `capped_totals` were `HashMap`s and Rust seeds each one differently per process. Only key
  order moved, never a value, so scores and reports were already stable; but it meant a golden
  snapshot could not be compared with `cmp` or a checksum, and no "output is bit-identical"
  gate could be built for future parallel work. All of them are now `BTreeMap`. Verified on
  five feeds: five consecutive runs of TCDD and three each of BART, TriMet, Tokyo and VBB are
  byte-identical, with content unchanged against the golden snapshots. Measured cost on VBB:
  median wall clock 7.12 → 7.17 s and peak RSS 2,317 → 2,340 MB. The determinism test now
  compares the whole serialized result rather than a subset of notice fields.
- **OPR_019 and OPR_020 now identify the trip, not just the calendar.** Both treated a route
  with two or more services active on the same date as an override conflict. That is normal
  operation: trains running in opposite directions use separate `service_id` values, and extra
  workings on the same route carry different train numbers. A conflict is now reported only
  when the *same* operational trip is active from two services on one day, identified by
  `direction_id`, `trip_short_name`, first departure time and the ordered stop sequence — the
  case the rules were written for, where a base calendar and its override both produce the same
  service. Signatures are computed only for routes with more than one service.
- **SHP_009 now reports each crossing location once, not once per shape.** Same cause as
  SHP_020: a switch or station approach appears in both directional shapes of a line, so
  emitting per shape counted one physical crossing several times. Measured on a rail feed,
  9 notices were 4 locations. Grouped by coordinate, represented by the smallest `shape_id`,
  with the count in `details.repeated_shapes`; the saturation threshold counts locations.
- **SHP_020 now reports each repeated location once, not once per shape.** Station throats and
  switch geometry appear in both the outbound and inbound shape of the same line, so emitting
  per shape counted the same physical point over and over: one rail feed showed 28 notices that
  were only 8 distinct coordinates. Findings are now grouped by coordinate, represented by the
  lexicographically smallest `shape_id`, with the repeat count in the message and in
  `details.repeated_shapes`. The saturation threshold counts distinct coordinates too.
- **CLD_007 no longer fires on feeds that only use calendar_dates.txt.** A feed may define its
  calendar entirely through `calendar_dates.txt`; GTFS allows this explicitly. In that shape
  every active day is an exception, so the rule's "more exceptions than half the active days"
  test was mathematically guaranteed to trigger and reported nothing about deviation from a
  base schedule — it simply read back the producer's modelling choice. The rule now requires
  `calendar.txt` to exist, matching the guard ARC_009 already uses. A missing base schedule is
  still reported by ARC_008 and the CAL rules.
- **CAL_010 and CAL_017 now read the feed's own context.** Both judged a service against an
  absolute rule that ignores what the feed is publishing. CAL_010 warned whenever a service
  ran seven days or fewer, which is meaningless in a feed covering only seventeen days: a
  train that runs on five of them is a normal timetable, not a stub. The day threshold now
  applies only when the feed publishes a window of 30 days or more; below that the test
  becomes a ratio, and a service active on less than 20% of the window is reported. CAL_017
  warned about every service starting in the future, so a valid timetable beginning in two
  days was an error while the rest of the feed ran normally. It now fires only when *no*
  service in the feed has started yet, which is the case it was written for. A service that
  has already expired counts as started; staleness is CAL_013's job. CAL_017 also emitted in
  hash order and is now sorted by `service_id`.
- **STM_045 and OPR_001 now read route_type.** Both applied a threshold calibrated for
  street-running transit to every mode. STM_045 rejected departure times past
  `24 + service_day_start_hour`, but long-distance rail legitimately writes 30:37, 33:56 or
  38:10 — GTFS encodes times after midnight as 24:xx and later, and folding them back into a
  24-hour day breaks the chronology of the trip. Rail trips now use
  `service_day_window_hours_rail` (default 48); genuine typos such as 99:00 are still caught,
  and STM_028 measures total trip length separately. OPR_001 warned about any gap over 240
  minutes, which is meaningless on intercity rail: nobody expects an hourly train between
  Ankara and Sivas, where a 580-minute gap is the timetable working as intended. Rail routes
  now use `max_headway_warning_min_rail` (default 720). OPR_005 is deliberately untouched — it
  already compares each route against the median and MAD of its own route_type and has no
  fixed threshold. Notices report the threshold that was applied.
- **VAT_002 and VAT_007 no longer ask for transfers that GTFS already implies.** Both rules
  suggested adding `transfers.txt` records for any stop several routes touch. But a transfer at
  the same `stop_id` is implicit — consumers already know passengers can change there, and
  `transfers.txt` exists to describe connections *between* stops, minimum times, or forbidden
  transfers. At a terminal where every train uses one `stop_id`, there was nothing to declare.
  Both rules now require a genuine gap: another stop within `max_transfer_distance_m` serving a
  route this stop does not, with no transfer recorded. Stops with a `parent_station` are also
  skipped, since the complex is already modelled — previously only the station itself was
  excluded, not its platforms. Both remain INFO and neither affects any score.
  VAT_007 additionally listed its routes in hash order and truncated to five *before* sorting,
  so which five appeared could change between runs; the list is now sorted first.
- **SHP_027 has been removed** (rule count 542 → 541). It reported a shape serving more than
  one stop pattern as a possible misassignment, but that reads the GTFS model backwards:
  `shapes.txt` describes the physical alignment while `stop_times.txt` describes where a train
  stops. Trains sharing a corridor and calling at different stations are the normal case, not
  an error, and narrowing the rule to mutually divergent patterns still flagged them. The one
  genuine signal underneath — a stop that is not on the shape it was attached to — is measured
  directly and better by GEO_009 and SHP_012. Our own measurement had already shown the rule
  was mostly firing on legitimate feeds: across 14,084 VBB shapes, 83% of SHP_012 findings had
  no SHP_027, and multi-pattern shapes had no more distant stops than single-pattern ones.
  Consumers keying on this id should drop it; nothing replaces it.
- **VAT_003 now counts timetables, not trip records.** Some producers write the same timetable
  as a separate `trip_id` for every operating date. VAT_003 emitted one notice per trip, so
  four real timetables surfaced as forty findings — and the damage was not only cosmetic: ten
  identical copies made up a quarter of their group and inflated the MAD, which masked the
  outliers the rule exists to find. Records sharing a pattern, a departure time and a duration
  are now collapsed into one timetable **before** the statistics run, and one notice is emitted
  per outlier timetable, carrying `details.duplicate_trips` and naming the repeat count in the
  message. The representative record is the lexicographically smallest `trip_id`.
  The ≥5 gate now counts distinct timetables, so a pattern with forty trips but only four
  timetables produces nothing: four observations cannot support a robust-z claim, and the old
  behaviour manufactured confidence by counting the same evidence ten times. Feeds that do not
  date-expand are unaffected.
- **Shape geometry rules now use wider thresholds on rail routes.** Six rules — GEO_006,
  GEO_007, GEO_009, SHP_012, SHP_014 and SHP_024 — measured every mode against thresholds
  calibrated for street-running transit, and flagged legitimate rail geometry as an error.
  Two assumptions break on rail. A station's `stop_lat`/`stop_lon` marks the platform or
  building centre while the shape follows a single track centreline, so a 100 m tolerance
  rejects a correct feed; and intercity track is legitimately simplified over long straight
  runs, where 13.4 km between consecutive shape points is real geometry rather than a gap.
  Rail shapes now use two new settings, `stop_far_from_shape_m_rail` (default 200 m) and
  `max_shape_jump_km_rail` (default 30 km); the street-running defaults are unchanged at
  100 m and 10 km. A shape counts as rail when **any** route using it is rail
  (`route_type` 2, 12 or 100–117, the same definition `max_speed_rail_kmh` and
  `max_trip_duration_hours_rail` already use), because a false positive here — calling
  correct geometry an error — costs more than a missed one. Notice messages report the
  threshold that was actually applied. Feeds containing rail routes will see fewer notices
  from these six rules; re-baseline Golden snapshots for them.
- **stop_times is now parsed in parallel on native targets.** It was the single largest stage
  left — 2.8 s of a 8.4 s run on VBB, with most cores idle while it ran. The ZIP entry is now
  decompressed once, split at line boundaries that are then aligned to a trip change, and the
  pieces are parsed concurrently before being merged. Aligning to trip boundaries matters:
  stop_times is grouped by trip, so no trip spans two pieces and STM_036's ordering state never
  has to be reconciled across a split. Measured on VBB (5.68M rows): K2::stop_times 2,820 →
  ~1,405 ms (2.0×), K2-validate 4,665 → ~2,467 ms, wall clock ~8.4 → ~6.9 s, peak RSS 2.50 →
  2.73 GB. Output is byte-identical to the serial path. WebAssembly keeps streaming row by row,
  as before.

### Fixed
- **Validation output was not deterministic.** The same binary, given the same feed and the same
  `--today`, produced different results from one run to the next: on VBB, 829 notices differed
  between two runs of the identical build. This predates the parallel work — it reproduced on a
  fully serial commit — and it quietly undermined golden snapshots, MobilityData parity
  measurements and any A/B comparison.

  The chain: several rules emit from a `HashMap`, whose iteration order differs per process.
  `dedup` then picked its keep-first representative from that order, using `sort_unstable_by` —
  whose own comment claimed to sort "stably" — over a key that could not tell two findings apart
  (`GEO_006` puts the segment only in `observed_value`; `line` is `None`). So which of a shape's
  two jump segments survived was decided by hash seeding.

  Fixed at each link: `dedup` sorts stably; notices are renumbered *after* dedup so ids follow
  the sorted order rather than emission order; `OPR_007` selects its duplicate stop by smallest
  `stop_id` instead of `HashMap::find`; and the `OPR_001`, `OPR_003`, `OPR_024` and `SHP_010`
  emission sites sort their keys before iterating. Verified on three feeds: VBB, TCDD and TriMet
  now produce byte-identical JSON across runs. A regression test validates the same feed four
  times in one process, which is stricter than separate runs because each `HashMap` instance is
  seeded independently.

  Two serialisation-order gaps remain, tracked separately: `Notice.details` and `NameIndex` are
  `HashMap`s, so serde writes their keys in varying order. That affects byte output only, not
  which findings are produced.

### Changed
- **`STM_028` gets a separate, higher threshold for rail — and reports it as info.** A single
  24-hour limit was wrong for long-distance rail: on the TCDD feed it fired six times and was
  wrong every time. Ankara–Kars runs 26:26, Ankara–Tatvan 26:37 and Kurtalan–Ankara 27:25 — real
  timetables, confirmed by the feed's author. Rail route types (2, 12 and the extended 100–117
  range) now use `max_trip_duration_hours_rail`, defaulting to 48 hours, and the notice drops to
  Info severity there: a train exceeding a day is worth seeing, not worth alarming over. Urban
  types keep the 24-hour limit at High, where that duration really does indicate a data error —
  verified in the same measurement: TCDD went 6 → 0 while VBB's single non-rail 27:25 finding
  stayed High. The remediation text is now one string covering both cases, because the locale
  dictionaries hold a single remediation per rule and a conditional variant could not be
  expressed under `--lang en/ja`.
- **CSV fields are borrowed instead of copied into owned `String`s.** Each parsed row built a
  `Vec<String>`, copying every field, and then wrapped those in a `Vec<Cow<str>>` — twelve
  allocations per row where one suffices. The comment justified it with "borrowing is not
  possible because raw_fields is reused on the next iteration", but the borrow ends when
  `process` returns, well before the buffer is refilled. Fields are now `Cow::Borrowed` on the
  common path, falling back to owned only for the rare invalid-UTF-8 line. Measured on VBB over
  three warm runs: K2::stop_times ~3,577 → ~2,916 ms, wall clock ~9.2 → ~8.7 s. Output
  byte-identical.
- **The CSV reader no longer calls `read` once per byte.** `ZipCsvReader::next_byte` pulled a
  single byte at a time through `BufReader::read(&mut [0u8; 1])` — roughly 402 million calls for
  stop_times.txt alone on VBB. The reader now owns its 64 KB window and advances an index,
  touching the underlying stream once per window. The CSV state machine is untouched. Measured
  on VBB across three warm runs: K2::stop_times 3,903 → ~3,577 ms, K2-validate 5,117 → ~4,665 ms,
  wall clock ~10.2 → ~9.2-9.5 s. Output byte-identical.
- **The CSV reader reuses its field buffers.** `ZipCsvReader::next_record` allocated a fresh
  `Vec` per field and dropped its capacity through `mem::take` on every delimiter — about 57
  million allocations on a feed the size of VBB (5.68M rows × ~10 fields). The buffers are now
  cleared and refilled in place. Measured on VBB: K2::stop_times 4,859 ms → 3,903 ms, wall clock
  11.14 s → 10.23 s, and peak RSS drops 2.85 → 2.55 GB. Field contents, field count and order
  are unchanged; the notice output is byte-identical.
- **K6 analytics now runs in parallel by default on native targets.** The machinery had been in
  place but behind an off-by-default feature flag, so every CLI run evaluated the fifteen
  independent K6 checks on a single core. Measured on VBB (5.68M stop_times, 602 MB expanded):
  K6 4,889 ms → 2,546 ms (1.92×), wall clock 13.07 s → 11.14 s. The notice output is
  byte-identical — the checks already merged in canonical order and renumbered against a single
  counter, which is what made the flag safe to flip. Peak RSS rises 2.39 → 2.85 GB.
  WebAssembly is unaffected: `crates/wasm` now pins `default-features = false`, so the browser
  keeps its serial path and its own `threads` feature governs parallelism there. On small feeds
  the change is invisible (TriMet: 4.76 → 4.68 s) because K6 is not the bottleneck at that size.
- **`TRP_025` no longer fires when `TRP_029` does.** TRP_029 reports that *no* trip declares
  `wheelchair_accessible`; TRP_025 reports that *over 80%* of them don't. 100% is above 80%, so
  a feed with no accessibility data at all produced both findings for one fact. TRP_025 is now
  scoped to 80–99% and TRP_029 keeps the 100% case, so each threshold reports once.

### Removed
- **STM_057, which read a conditional sentence of the spec as an unconditional one.** It
  required two `stop_times.txt` records for every `location_id` and every `location_group_id`
  in a trip. The spec says something narrower: "Travel **within the same** location group or
  GeoJSON location requires two records in `stop_times.txt` with the same `location_group_id`
  or `location_id`." Two records describe a journey that begins and ends inside one zone. An
  ordinary point-to-point Flex trip visits each zone once, and the rule rejected it as a
  critical specification error — a publish blocker on correct data. Its card claimed no false
  positive was possible. Nothing falsifiable remains once the conditional is respected: a trip
  whose single record is a Flex location is already `STM_033`, "trip with one stop". Removal
  covers the registry entry, the AUTHORITY row, the `removed_ids` guards, the K6 emit site,
  both integration tests, the emit-proof fixture, the generated RULES files, the UI and CLI
  locales in three languages, the card, and the rule count in the three READMEs. 545 → 544.

- **Five more `XFL_*` rules that restated a foreign-key violation another rule already
  reported.** `XFL_005` turned out not to be an isolated mistake but a family pattern: of the
  nine XFL rules emitting a feed-level summary, six were summarising a set that a per-row rule
  had already flagged, under the same severity and class.

  | Removed | Kept | Shared condition |
  |---|---|---|
  | `XFL_001` | `TRP_003` | `trips.service_id` not in calendar/calendar_dates |
  | `XFL_003` | `TRP_004` | `trips.shape_id` not in shapes |
  | `XFL_004` | `FRL_002` | `fare_rules.route_id` not in routes |
  | `XFL_007` | `RTS_002` | `routes.agency_id` not in agency |
  | `XFL_009` | `STP_015` | `stops.level_id` not in levels |
  | `XFL_010` | `FRQ_001` | `frequencies.trip_id` not in trips |

  `XFL_007` and `RTS_002` even carried the same title. On a feed holding one of each violation
  the duplication cost 4 spurious publish blockers and 13.3 points of publication score
  (58.1 → 71.4, measured). The per-row rule survives in every case: it reports the offending
  line and names the entity, where the XFL summary only restated the same set feed-wide.

  `STP_015` is raised from Medium to Critical: `XFL_009` reported the same violation as
  Critical, so leaving `STP_015` at Medium would have quietly dropped `level_id` integrity out
  of the R1 publish gate. Blocks entries move to the surviving twin (`OPR_016` to `TRP_003`), and
  the blocks lists naming a removed rule now name its twin. Rule count: 542 → 536.
- **`XFL_005` — it reported the same violation as `STM_002`.** Both fired on a `stop_id` used in
  `stop_times.txt` but missing from `stops.txt`, and not by coincidence: the `bad_stop_ids` set
  was built inside the `STM_002` loop and handed to `check_xfl`, so XFL_005's input *was*
  STM_002's output. Both were Critical/Spec, so one missing stop produced two R1 publish
  blockers, two penalties against the publication score, and two separate entries in the R9 fix
  queue — while a single edit to `stops.txt` closed both. On a real feed with one missing stop
  this cost 6.4 points of publication score. `STM_002` is the surviving rule: it carries the
  line number and aggregates per distinct `stop_id`, whereas XFL_005 only summarised the same
  set feed-wide. XFL_005's `blocks` entries (`STP_012`, `DQ_005c`) moved to `STM_002`, and the
  `ARC_004` blocks list now names `STM_002` in its place. Rule count: 543 → 542.

## [0.7.0] - 2026-07-26

> **Scores are unchanged.** No rule, threshold or pipeline stage was touched in this release:
> `core`, `rules`, `pipeline`, `config` and `wasm` are byte-for-byte the 0.6.0 logic. A feed
> validated with 0.7.0 produces exactly the 0.6.0 numbers, so no Golden re-baseline is needed.

This release is about the command-line interface. The CLI existed as a thin wrapper — one
subcommand, six flags, no tests — which was enough to run a validation by hand but not enough
to build on: its exit code could not gate CI, its findings could not be narrowed to the
official GTFS Spec, its JSON forced consumers to unwrap an enum, and it had no English or
Japanese output at all. The web UI, meanwhile, had all of that.

### Added
- **`--class` filter (CLI).** Notices can be narrowed to one or more rule classes
  (`spec,interop,quality,analytics`), so a consumer can ask for the official GTFS Spec
  violations alone without post-processing the JSON.
- **`--min-severity` (CLI).** `--severity` matches one severity exactly; the new flag keeps
  that severity and everything worse, which is what a "critical and high" sweep needs.
- **`--fail-on` / `--fail-on-class` (CLI).** Exit 1 previously meant "any notice at all",
  including INFO — true for essentially every real feed, which made the exit code useless as
  a CI gate. These flags scope the failure to what the pipeline is actually gating on.
- **`rules` subcommand (CLI).** Lists the rule registry (`id`, `severity`, `class`,
  `authority_source`, `base_effort`, `blocks`, `title`) as text or JSON, so an integrating
  project can build its rule dictionary without scraping the docs.
- **`--version`, `--pretty`, `-o/--output` (CLI).** The binary had no version flag at all.
- **`--lang tr|en|ja` (CLI).** The pipeline emits its finding texts in Turkish, so the CLI —
  unlike the web UI — had no English or Japanese output at all. Notice titles, messages and
  remediations are now translated through the very dictionaries the UI uses, with the UI's
  fallback chain (requested language → English → the pipeline's Turkish). Rule ids, severities
  and classes stay machine-readable in every language. The dictionaries are derived from
  `ui/src/locales/{en,ja}.ts` by `npm run locales:export` and embedded in the binary; the
  locale files remain the single source of truth and `locale-parity.test.ts` fails on drift.
- **Prebuilt CLI binaries.** Building from source was the only way to get the CLI, which rules
  it out for anyone without a Rust toolchain. Pushing a `v*` tag now builds Linux, macOS and
  Windows binaries and attaches them to a GitHub Release. The release is assembled as a draft
  and only published once every platform succeeds, and each binary must report the tag's
  version before it is uploaded.
- **Feed from stdin (CLI).** `validate -` reads the ZIP from standard input, so a feed can be
  piped straight from `curl` without a temporary file.
- **CLI test suite.** The crate shipped without tests; exit codes, filter semantics, the JSON
  envelope and the registry listing are now covered.

### Changed
- **BREAKING — the `--json` envelope is flat.** Output was the raw serde form of the
  `ValidateResult` enum, so consumers had to unwrap `{"Ok":{…}}` or `{"Fatal":{…}}`. It is now
  a flat object tagged by a `status` field (`"ok"` / `"fatal"`), with the validation result's
  fields at the top level. The enum representation is unchanged at the WASM/UI boundary.
- **BREAKING — `name_index` is no longer included in `--json` by default.** The stop, route and
  shape lookup tables (including full shape geometry) dominated the payload on large feeds
  while most automation never reads them. Pass `--include-name-index` to restore it.
- **BREAKING — `--summary` and `--json` are now mutually exclusive.** Passing both used to
  silently ignore `--summary`.

### Fixed
- **CLI filters no longer flip the publish verdict.** `--rule` / `--severity` recomputed R1
  over the filtered subset, so hiding the critical SPEC notices reported `publishable: true`
  for a feed with publish blockers — while the R5 scores, left untouched, still showed the
  penalty. Filters are display-only now: R1 and R5 always describe the whole feed, and the
  active filter is disclosed in the output (`filtered` in JSON, `filter:` in the summary).

## [0.6.0] - 2026-07-17

> **Scores are not comparable to 0.5.0.** Several changes move a feed's numbers even though
> the feed is unchanged: false positives were removed from five rules and two rules were
> regrouped. Re-baseline any Golden snapshots after upgrading.

This release is the result of running 250 feeds sampled across 71 countries from the
MobilityData catalogue and comparing every finding against MobilityData's own report for the
same snapshot. Our test corpus had been three feeds — BART, Tokyo Toei, TriMet — and every
bug below is one that corpus could not surface: they need non-ASCII text, minute-rounded
times, a repeated stop name, a `", "` separator, or a multi-agency feed.

### Added
- **`validate_with_today` (WASM).** The browser evaluated calendar rules against the machine's
  clock, so a run could not be reproduced later and a diff mixed code changes with the date
  shift. The date can now be supplied explicitly, mirroring the CLI's `--today`. `validate`
  delegates to it, so there is one code path and no behaviour change.

### Fixed
- **Valid feeds were rejected outright when a header read split a UTF-8 character.** K1 reads
  only the first 8 KB of `trips.txt`, `stop_times.txt` and `calendar_dates.txt`; when that cut
  landed inside a multi-byte character, the truncated tail was read as invalid encoding and a
  required file turned it into a fatal error — the feed produced no analysis at all. Only feeds
  carrying non-ASCII text in those files were affected, and only when the byte offset fell
  unluckily. Found by running 250 feeds from the MobilityData catalogue: Japanese, Lithuanian
  and Thai feeds were rejected while MobilityData reported two of them with zero errors.
- **`FLG_002` reported false criticals for valid Fares v2 networks.** A `network_id` may be
  declared in `networks.txt`, in `routes.txt`, or in `route_networks.txt`; only the first was
  recognised, so feeds declaring networks the other way had every `fare_leg_rules` reference
  flagged as an undefined network. `route_networks.txt` is now parsed rather than merely
  detected. On TriMet this removed all 7 criticals and raised the Publication Score from 89.3
  to 100.
- **`STM_012` called a stop pair impossible on a fixed 1 km distance.** When two stops share a
  whole-minute timestamp the real travel time is unknown — minute rounding hides anything from
  0 to 59 seconds — yet a bus covering 1.1 km within that minute only needs 66 km/h. The
  distance must now be unreachable even if a full minute had elapsed
  (`max_speed_kmh(route_type) / 60`), so the check tightens for slow modes (cable car: 0.5 km)
  and relaxes for fast ones (rail: 5 km). One corpus feed drops from 42 findings to the single
  29.4 km jump that MobilityData also reports.
- **`TRP_020` flagged headsigns that correctly name the last stop.** The rule excluded the
  terminal by `stop_id` but matched candidates by name, so a trip was flagged whenever an
  earlier stop shared the terminal's name — separate platform records carry different ids. One
  feed drops from 9,162 findings to 171 (MobilityData: 19); on Tokyo Toei all 156 findings were
  this false positive and are now gone.
- **`RTS_019` treated different operators' route numbers as duplicates.** Two agencies each
  running a route "10", or a bus "10" beside a tram "10", are ordinary — a passenger tells them
  apart by operator or mode, and GTFS scopes name uniqueness to one `route_type` under one
  `agency_id`. Both are now part of the key; one corpus feed drops from 32 findings to 3,
  matching MobilityData exactly.
- **`STP_030` counted entrances as a station's children.** `parent_station` is also written by
  entrances and generic nodes, but a vehicle only stops at a platform, so a station holding six
  entrances and no platform was silently accepted. Only `location_type` 0 or empty now counts,
  and the message says the station has no platform instead of claiming nothing references it.
- **`RTS_023` ignored `route_desc` that repeats the short name.** It compared only against
  `route_long_name`; MobilityData checks both names. On one corpus feed all 436 of its findings
  were short-name matches and we reported none. The rule and its title in all three languages
  now say `route_desc` repeats *a route name*, and the message names the field that matched.

### Changed
- **`STM_014` findings are grouped per route, direction and segment.** A single bad segment
  produced one finding per trip crossing it — on TriMet, 497 findings all pointed at the same
  two segments. Each finding now carries the affected trip count, a trip sample and the speed
  range. Thresholds, severity and detection are unchanged; only presentation.
- **`DQ_016` reports one summary per file instead of one finding per row.** Leading and
  trailing whitespace is a single producer habit — most often writing `", "` as the separator —
  and it then appears on every row of every file. One corpus feed produced 2,361,873 findings,
  98.6% of its total, against MobilityData's 12, which is the volume that exhausts browser
  memory. The detection is unchanged and still correct (RFC 4180 makes the space part of the
  field; MobilityData's parser trims it): each finding now carries the affected row count and
  the columns involved. That feed drops to 7 findings and its total from 2.4M to 43k.

### Internal
- `RULES.md` / `RULES.en.md` / `RULES.ja.md` are generated from the rule registry, but nothing
  enforced regeneration and they had drifted. A test now ties both together.
- `ARC_029` (decompression guard) is proven end-to-end: a zip bomb reaching the validator
  returns the expected fatal, and a legitimate small high-ratio file does not trip the guard.

## [0.5.0] - 2026-07-11

> **Scores are not comparable to 0.4.0.** This release continues the authority-based
> reclassification started in 0.4.0: more rules moved between classes, so a feed's Overall
> and Publication scores can shift even though the feed is unchanged and detection is
> identical. Re-baseline any Golden snapshots after upgrading.

### Added
- **Command-line interface.** A new `gtfs-cli` crate ships the `gtfs-analyzer` binary:
  `gtfs-analyzer validate feed.zip` with `--json`, `--summary`, `--rule <ID>`,
  `--severity <level>`, `--config <file>`, `--today <YYYYMMDD>`. Exit codes: `0` no notices,
  `1` notices present, `2` fatal / config error. It runs the same validation core as the web
  app — no separate logic.

### Changed
- **Authority-based classification completed.** Every `Spec` rule card must now cite an
  explicit `gtfs.org` field anchor, enforced by a test gate (the earlier warn-mode was
  retired). Rules lacking an explicit GTFS Schedule normative basis were reclassified off
  `Spec`/`Interop`:
  - Interop rules matching only project-specific behaviour (no MobilityData / Google /
    regional parity) moved to `Quality` or `Analytics`.
  - `XFL_020` / `XFL_021` (transfers cross-file consistency): `Spec` → `Quality` — no explicit
    `transfers.txt` normative clause and no verified external parity.
  - `TRP_017` (frequencies trip missing `stop_times`): `Interop` → `Quality` — MobilityData's
    `unused_trip` is a different condition, so there is no exact-notice parity.
  - Google Transit checks are grouped under a dedicated `GoogleTransitInterop` authority.
  - Detection is unchanged throughout — the same issues are still reported; only class labels
    and their scoring weights moved.
- `ATR_009` was mislabelled "attribution_phone invalid"; it actually flags rows where more
  than one of `agency_id` / `route_id` / `trip_id` is set. Registry title, rule message, and
  the en/tr/ja locales were corrected (no behaviour change).
- Interop rules no longer appear in the R1 publishability report (view-metadata cleanup).

### Fixed
- On the file map, shape geometry for trip-context rules (e.g. STM_014, OPR_007, STM_017) is
  now fetched on demand in deferred (large-shape) mode, so the route line renders alongside
  the stop pins instead of pins alone.

### Internal
- Classification audit ledgers are kept out of the public repository.

## [0.4.0] - 2026-07-09

> **Scores are not comparable to 0.3.x.** This release recalibrates how rules are
> classified and how the Publication Score is computed. A feed's numbers can move
> substantially even though nothing about the feed itself changed. Re-baseline any
> Golden snapshots after upgrading.

### Changed
- Rule classification is now authority-based. The `Spec` class is reserved for cases the
  official GTFS Schedule Reference explicitly requires, forbids, or invalidates (required /
  conditionally required / conditionally forbidden fields, enum values, foreign keys,
  uniqueness, format constraints). Rules previously labelled `Spec` on weaker grounds
  (MobilityData parity, best practice, or derived/project-specific checks) were reclassified
  to `Interop`, `Quality`, or `Analytics` to match their real authority. Detection is
  unchanged — the same issues are still reported; only the class label and its scoring weight
  moved. The overall score (Spec 40% / Interop 30% / Quality 20% / Analytics 10%) shifts
  accordingly.
- The Publication Score and the R1 publishability decision now gate on `Spec + Critical`
  only — the official GTFS specification gate. `Interop` findings (even Critical/High) no
  longer block publication or lower the Publication Score; interoperability readiness is
  reported separately through the Interop Score and R8. This also removes the artificial
  Publication-Score drop that occurred when a rule moved between the `Spec` and `Interop`
  classes.

### Removed
- The "conditionally publishable" state (R1 conditional blocker / `ConditionalBlocker`
  label). A feed is now either spec-publishable or not; consumer-compatibility warnings are
  surfaced via the Interop Score, R8, and the R9 `interop` label.

## [0.3.1] - 2026-07-02

### Fixed
- SHP_005 (`shape_dist_traveled` decreasing) now evaluates values in `shape_pt_sequence`
  order instead of file-row order. GTFS does not require `shapes.txt` rows to be pre-sorted
  by sequence, so feeds that list shape points out of sequence order (valid) produced
  spurious CRITICAL errors — e.g. all 5,774 on the Athens feed (mdb-3220) were false
  positives (file order shows 5,774 decreases; sequence order shows 0, matching
  MobilityData). The check moved to the stage that already sorts shape points by sequence;
  no other rule was affected. On Athens: overall 79.2 → 84.8, publish/spec 86.2 → 100.

## [0.3.0] - 2026-07-02

### Added
- Load a GTFS feed directly from a URL (#45): the browser fetches the feed client-side —
  no backend, and the feed data stays on the device. Works for CORS-enabled hosts such as
  the Mobility Database catalog; other hosts fall back cleanly to download-and-drop.
- Run-to-run comparison page (#21): compare the currently analyzed feed with an older
  Golden JSON, including fixed/new/increased/decreased rules, score, severity, class,
  feed-size, date-range, and normalized notice-density deltas.
- Golden JSON v4 with an exact UTC `generated_at` timestamp, file row/byte counts,
  feed metrics, analysis settings, rule metadata, and severity/class totals. Golden
  v1–v3 files remain importable with clearly marked limitations.

### Changed
- The downloaded Golden snapshot is byte-deterministic again for git-tracked regression
  baselines (#42): it omits the per-second `generated_at` while keeping the day-granular
  `validate_date`; the in-app comparison keeps its live timestamp.
- CAL_006 (all weekday columns are 0) and RTS_020 (route_url equals agency_url) are now
  Info, matching MobilityData; CAL_006 is reframed as a dates-only hint rather than
  "service never runs".
- The Memory64 package (`pkg64`) is now optimized with `wasm-opt` (~2.37 MB → ~2.02 MB).

### Fixed
- STP_021 no longer flags valid Entrance/Exit stops. It now targets Boarding Areas
  (`location_type=4`) that lack a platform parent, removing high-severity false positives
  (e.g. 132 on the BART feed) that skewed the quality score.
- Calendar-analytics over-fire on feeds that model one operational calendar as many
  service-id variants (#30): CAL_007/CAL_012 gaps and CAL_013 expiries are aggregated by
  signature, so each is reported once with the affected services listed.

## [0.2.0] - 2026-06-28

### Added
- Automatic dual-runtime selection: browsers with WebAssembly Memory64 use the
  wasm64 serial engine; other browsers fall back to wasm32 threaded or serial mode.
- Active engine badge and diagnostic export metadata.
- Debug overrides: `?wasm32=1`, `?wasm64=1`, and `?serial=1`.

### Performance
- Large feeds can exceed the wasm32 4 GB linear-memory ceiling when the browser
  supports Memory64. A 250 MB feed with 34.5 million stop-times completed at about
  5.3 GB.
- wasm32 and wasm64 output parity is checked with a deterministic Golden snapshot.

## [0.1.4] - 2026-06-24

This release adds the **Interactive GTFS File Map** and substantially improves the
reliability of large feeds under WebAssembly. Before 0.1.4, VBB-class feeds (e.g.
VBB Berlin, ~282k trips / 6.3M stop_times) either ran close to the 4 GB wasm32
memory ceiling or failed during result serialization; 0.1.4 brings peak memory down
to roughly **2.74 GB**, an improvement of about **1.3 GB** of headroom.

### Added
- **Interactive GTFS File Map** that combines GTFS file relationships with the real
  analyzer findings for the loaded feed.
- Per-file finding count, severity, row count, and missing/clean status.
- Direct navigation from a file into the filtered Detail and Fix views.
- File-type icons, dark theme, and a mobile layout; non-spec files are shown
  separately.
- Turkish, English, and Japanese UI strings for the File Map.
- Diagnostic information showing the last completed pipeline stage on validation
  errors and timeouts.

### Performance
- Reduced WASM peak memory on the VBB Berlin test feed from roughly **4.0 GB (or a
  serialization failure)** to about **2.74 GB**.
- `CompactStopTime` row size reduced from **168 to 96 bytes** (`size_of`): dead flag
  fields were removed and `stop_headsign` is boxed.
- Removed about **454 MB** of unused capacity in the `stop_times` row buffer by
  reserving from the actual line count instead of `text.len() / 40`.
- Removed the second, borrowed copy of `trip_stop_set` that was built in the K4
  cross-reference stage.
- `trip_stop_set` is now freed immediately after K4 so K6 allocations can reuse that
  space, lowering peak memory.
- Added a large-feed mode to the name index: above a deterministic trip-count
  threshold, per-trip and map-only label fields are skipped (notices fall back to raw
  IDs) to avoid serialization OOM; small and normal feeds are unchanged.
- Reduced several high-volume intermediate notice emitters (TRP_020, SHP_022,
  STP_022, PTH_008).

### Fixed
- Large GTFS feeds that previously approached the wasm32 4 GB limit or ran out of
  memory can now be analyzed more safely.
- **STM_014** (fast travel) false positives on feeds using extended European
  `route_type` codes (S-Bahn, U-Bahn, tram, regional rail) — speed thresholds are now
  mapped to the correct vehicle category, so legitimate high-speed rail is no longer
  flagged.
- The File Map no longer disappears entirely when a severity filter is applied.
- File and group colors are now correct in the dark theme.
- Improved the readability of link and field labels in the GTFS file relationship view.

## [0.1.3] - 2026-06-22

This release focuses on real-feed accuracy: several rules that produced large numbers
of false positives on production feeds (TriMet, Tokyo Toei, BART) were corrected, and
a deterministic Golden JSON snapshot export was added for version-to-version
regression comparison. The rule set grew from 518 to 526.

### Added
- **Golden JSON snapshot export** on the Export tab — a deterministic per-rule
  aggregate (scores, severity counts, per-rule counts, feed metrics) intended for
  comparing validator output across versions. The download is named
  `<feed>_<date>_<version>.json` and embeds `app_version`; feed contents are never
  included.
- New rules (518 → 526): **CAL_024** (block trips with overlapping service, moved from
  TRP_030), **GEO_022** (stop coordinate near a pole), **AGN_017** (inconsistent
  `agency_lang`), **JPN_011** (`agency_id` required even for single-agency GTFS-JP
  feeds), **STP_037 / STP_038** (`wheelchair_boarding` completeness), **FTR_009 /
  FTR_010 / FTR_011** (conditional `transfer_count` / `duration_limit_type`).
- Debug bundle export, a route trip-pattern summary modal, and an Export Summary Table
  card (copyable + PNG). R2 rule codes now link to the GTFS specification.

### Changed
- **Breaking (rule IDs):** `TRP_030` is renamed to `CAL_024` and moved to the CAL group.
- Large false-positive reductions on real feeds:
  - **TRP_022** — cross-calendar block overlaps are no longer flagged; only services
    active on the same day can conflict (TriMet: ~201k → ~900).
  - **TRP_011** — skipped when the route itself is named (TriMet: ~52k → 0).
  - **VAT_001** — temporal route splits (same short name, disjoint calendars) are
    suppressed; both route IDs are named in the message.
  - **VAT_003** — trip durations are deseasonalized by time-of-day band and grouped by
    stop pattern before the robust outlier test.
  - **TRP_020** — consecutive duplicate stops (dwell/timepoint doubling) are no longer
    treated as turnarounds.
  - **OPR_005** — now a relative service-frequency outlier per `route_type` baseline.
  - Also: STP_016, TRN_010, FPD_001.
- **CAL_007 / CAL_012** no longer double-report the same calendar gap.
- High-volume notices are aggregated to feed-level summaries where appropriate:
  STM_017, STM_050, TRN_007, STP_022, RTS_017.
- STP_029 threshold raised to 150 m, severity lowered to Medium. ARC_009 empty optional
  files downgraded from critical to info. OPR_015 fires only for bidirectional routes.
  STM_045 now respects `service_day_start_hour`.
- Rule messages enriched with `route_short_name` and trip departure time (EN/JA parity).
  `RULES.md` / `RULES.en.md` / `RULES.ja.md` regenerated (526 rules).

### Fixed
- Build warning on `service_day_start_hour` (useless comparison).
- `wasm:threads` build on Windows.
- Archive validation: ARC_017 coverage and an ARC_009 false positive.
- CI: `npm audit` blocking for production dependencies; tarpaulin LLVM engine to avoid
  a ptrace segfault.

### Internal
- Runtime emit-proof harness with a `coverage_debt` ledger proving every emittable rule
  actually fires, plus a static emit-coverage test that every canonical rule ID is
  referenced in production code (#5).

## [0.1.2] - 2026-06-16

⭐ **GTFS-JP (Japan profile) support.** Profile detection with a GTFS-JP badge, plus
10 GTFS-JP rules (JPN_001–010): ja-Hrkt (kana) readings for stop / route / trip /
agency names; `office_jp` / `agency_jp` / `routes_jp` foreign-key checks; and the
profile's mandatory `translations.txt`, fare files and `feed_info.txt`.

This release also closes the highest-impact validation coverage gaps — STM_050
(missing timepoint value), STM_051/052 (forbidden Flex pickup/drop-off
types), FRQ_011 (overlapping frequency), SHP_028/029 (equal shape distance with
differing coordinates) — and adds a generator that keeps `RULES.md` / `RULES.en.md` /
`RULES.ja.md` in sync with the rule registry so the documented rule list can no longer
drift. The Fix page gains a collapsible rule-score summary (R9) and multi-select chip
filters (R2).

### Features
- Fully client-side GTFS validation and analysis in the browser (WebAssembly); uploaded
  feeds never leave the user's device.
- 518 validation and analysis rules across spec compliance, interoperability, quality,
  and operational analytics, each tagged with a rule code, class, and severity.
- Feed Calendar report section: feed validity window (from `feed_info`), actual service
  coverage with a coverage figure and a proportional timeline, and a report generation
  timestamp.
- Two independent scores (Publish / Quality) and a prioritized fix queue.
- Interactive map visualization for geographic findings (deviating routes, broken
  coordinates, unreachable stops, pathways, etc.).
- GTFS Flex and Fares v2 validation.
- Multilingual UI and reports: Turkish, English, Japanese.
- Export to HTML, CSV, JSON, PDF.

### Tooling / CI
- CI with Rust + TypeScript unit tests, E2E (Playwright), coverage gating, and a security
  audit (`cargo audit` blocking; `npm audit` reported, non-blocking).
- GitHub Pages deploy builds from source to guarantee the live site matches `HEAD`.

[0.27.0]: https://github.com/ttezer/gtfs-analyzer/compare/v0.26.0...v0.27.0
[0.26.0]: https://github.com/ttezer/gtfs-analyzer/compare/v0.25.0...v0.26.0
[0.25.0]: https://github.com/ttezer/gtfs-analyzer/compare/v0.24.0...v0.25.0
[0.24.0]: https://github.com/ttezer/gtfs-analyzer/compare/v0.23.0...v0.24.0
[0.23.0]: https://github.com/ttezer/gtfs-analyzer/compare/v0.22.0...v0.23.0
[0.22.0]: https://github.com/ttezer/gtfs-analyzer/compare/v0.21.0...v0.22.0
[0.21.0]: https://github.com/ttezer/gtfs-analyzer/compare/v0.20.0...v0.21.0
[0.20.0]: https://github.com/ttezer/gtfs-analyzer/compare/v0.19.0...v0.20.0
[0.19.0]: https://github.com/ttezer/gtfs-analyzer/compare/v0.18.0...v0.19.0
[0.18.0]: https://github.com/ttezer/gtfs-analyzer/compare/v0.17.0...v0.18.0
[0.17.0]: https://github.com/ttezer/gtfs-analyzer/compare/v0.16.0...v0.17.0
[0.16.0]: https://github.com/ttezer/gtfs-analyzer/compare/v0.15.0...v0.16.0
[0.15.0]: https://github.com/ttezer/gtfs-analyzer/compare/v0.14.0...v0.15.0
[0.14.0]: https://github.com/ttezer/gtfs-analyzer/compare/v0.13.1...v0.14.0
[0.13.1]: https://github.com/ttezer/gtfs-analyzer/compare/v0.13.0...v0.13.1
[0.13.0]: https://github.com/ttezer/gtfs-analyzer/compare/v0.12.0...v0.13.0
[0.12.0]: https://github.com/ttezer/gtfs-analyzer/compare/v0.11.1...v0.12.0
[0.11.1]: https://github.com/ttezer/gtfs-analyzer/compare/v0.11.0...v0.11.1
[0.8.0]: https://github.com/ttezer/gtfs-analyzer/compare/v0.7.0...v0.8.0
[0.1.3]: https://github.com/ttezer/gtfs-analyzer/compare/v0.1.2...v0.1.3
[0.1.2]: https://github.com/ttezer/gtfs-analyzer/releases/tag/v0.1.2
