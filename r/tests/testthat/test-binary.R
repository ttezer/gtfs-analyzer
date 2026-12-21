test_that("GTFS_ANALYZER_BIN takes precedence", {
  fake <- tempfile()
  file.create(fake)
  withr_env <- Sys.getenv("GTFS_ANALYZER_BIN", NA)
  on.exit(if (is.na(withr_env)) Sys.unsetenv("GTFS_ANALYZER_BIN") else Sys.setenv(GTFS_ANALYZER_BIN = withr_env))
  Sys.setenv(GTFS_ANALYZER_BIN = fake)
  expect_identical(ga_binary(), normalizePath(fake))
})

test_that("a version or platform without a pinned checksum is refused", {
  pinned <- gtfsanalyzer:::ga_pinned_checksum
  version <- gtfsanalyzer:::ga_engine_version
  expect_error(pinned("0.0.0", "x86_64-linux"), "No pinned checksum")
  expect_error(pinned(version, "sparc-solaris"), "No pinned checksum")
  expect_identical(pinned(version, "x86_64-linux"),
                   gtfsanalyzer:::ga_checksums[[version]][["x86_64-linux"]])
})

test_that("platform string uses release asset naming", {
  expect_match(gtfsanalyzer:::ga_platform(), "^(x86_64|aarch64)-(linux|macos|windows)$")
})

test_that("ga_verify_sha256 accepts a matching digest and rejects a wrong one", {
  skip_if_not_installed("openssl")
  path <- tempfile()
  writeBin(charToRaw("abc"), path)
  on.exit(unlink(path))
  abc <- "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
  expect_true(gtfsanalyzer:::ga_verify_sha256(path, abc))
  expect_true(gtfsanalyzer:::ga_verify_sha256(path, toupper(abc)))
  expect_error(gtfsanalyzer:::ga_verify_sha256(path, strrep("0", 64)), "Checksum mismatch")
})

test_that("every pinned checksum is a 64-digit hex string for the four platforms", {
  for (version in names(gtfsanalyzer:::ga_checksums)) {
    sums <- gtfsanalyzer:::ga_checksums[[version]]
    expect_setequal(names(sums), c("x86_64-linux", "aarch64-macos", "x86_64-macos", "x86_64-windows"))
    expect_true(all(grepl("^[0-9a-f]{64}$", sums)))
  }
  expect_true(gtfsanalyzer:::ga_engine_version %in% names(gtfsanalyzer:::ga_checksums))
})

test_that("pruning removes only engine version directories that are not kept", {
  root <- tempfile()
  dirs <- file.path(root, c("0.23.0", "0.24.0", "0.25.0", "notes"))
  for (d in dirs) dir.create(d, recursive = TRUE)
  file.create(file.path(root, "0.23.0", "gtfs-analyzer"), file.path(root, "1.0.0"))
  on.exit(unlink(root, recursive = TRUE))
  gtfsanalyzer:::ga_prune_cache(c("0.24.0", "0.25.0"), root)
  expect_setequal(list.files(root), c("0.24.0", "0.25.0", "notes", "1.0.0"))
  expect_silent(gtfsanalyzer:::ga_prune_cache("0.25.0", tempfile()))
})

test_that("a failed download gives one readable error and restores the timeout", {
  before <- getOption("timeout")
  missing <- paste0("file://", if (.Platform$OS.type == "windows") "/",
                    normalizePath(tempdir(), winslash = "/"), "/no-such-archive")
  expect_no_warning(
    expect_error(gtfsanalyzer:::ga_download(missing, tempfile()), "Could not download")
  )
  expect_identical(getOption("timeout"), before)
})
