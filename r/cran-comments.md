## Submission

This is a resubmission of a new package (previously submitted as 0.1.0 and
0.1.3). The
review asked us not to install software in functions, examples or vignettes, not
even in \dontrun{}. Changes:

* Removed the \dontrun{} example of ga_install(), the only example that
  installed anything. The package has no vignettes.
* Removed the only call to ga_install() from the tests; they now test the
  internal checksum lookup instead.
* No other function, example or test installs software. ga_install() remains as
  a dedicated function that runs only when the user calls it; its name and
  help page say that it installs the executable.
* The pinned 'GTFS Analyzer' engine version has changed from 0.23.0 to 0.25.0
  since the first submission.

Changes in 0.1.4, made after checking the package against the CRAN policy again:

* ga_install() removes outdated engine versions from the user cache directory.
* A failed download gives one informative error, and the time limit is raised
  to at least 300 seconds.
* The copyright holder named in LICENSE is listed in Authors@R (role cph).

## R CMD check results

0 errors | 0 warnings | 1 note

* checking CRAN incoming feasibility ... NOTE
  New submission

## Notes for the reviewer

* The package is an interface to the 'GTFS Analyzer' command line validator,
  an open-source executable (MIT) declared in SystemRequirements. Nothing is
  downloaded unless the user calls ga_install(). That function downloads the
  executable for the pinned engine version from the project's GitHub release,
  verifies its SHA-256 against a value pinned in the package (it stops if the
  suggested package 'openssl' is not available, so there is no unverified
  path) and writes it below tools::R_user_dir("gtfsanalyzer", "cache").
* Tests and examples that need the executable are skipped when it is not
  available, so the package checks without network access or the executable.

## Test environments

* local macOS (aarch64), R 4.6.2
* GitHub Actions: ubuntu-latest, macos-latest, windows-latest (release R),
  with the executable built from source
