# gtfsanalyzer 0.1.4

* `ga_install()` removes outdated engine versions from the user cache. The
  version just installed and the version the package is pinned to are kept.
* `ga_install()` allows at least 300 seconds for the download and gives one
  readable error when the file cannot be fetched.
* Help pages render code and links instead of showing the raw markup.
* `DESCRIPTION` names the copyright holder given in `LICENSE`.

# gtfsanalyzer 0.1.3

* The help page of `ga_install()` no longer has an example, and the tests no
  longer call it, so checking the package never starts an installation.

# gtfsanalyzer 0.1.2

* Pinned to GTFS Analyzer engine 0.25.0.

# gtfsanalyzer 0.1.1

* Pinned to GTFS Analyzer engine 0.24.0.

# gtfsanalyzer 0.1.0

* Initial version: `ga_install()`, `ga_binary()`, `ga_analyze()`,
  `ga_compare()` and `ga_rules()`.
* Pinned to GTFS Analyzer engine 0.23.0, the first release with SHA-256
  checksums, so `ga_install()` can download and verify the executable.
