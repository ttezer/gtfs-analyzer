# Locating and installing the GTFS Analyzer executable.

# Engine version this package release is built and tested against.
ga_engine_version <- "0.25.0"

# SHA256 of each release archive, per engine version and platform. Filled from
# the release's SHA256SUMS file when the pinned engine version changes. A
# version or platform without an entry cannot be installed by `ga_install()`:
# there is deliberately no unverified download path.
ga_checksums <- list(
  "0.25.0" = c(
    "x86_64-linux"   = "d732fc8f27a5ad54683cec7069b6c42a7cc1ff1a77568c6de1e4cda2e1d8342f",
    "aarch64-macos"  = "4bf7fa97cc253e9ff02911733e0bcf955dab97a6e008695d74fe3fbb20c8a423",
    "x86_64-macos"   = "8f440674e4829d668263ceba7ad9e0f71daaa3cf593da0479b95693009bd297b",
    "x86_64-windows" = "edbbe1ffa6a7ae7328ad82861ae3be10ed25d7e11135d3804f6de5079286c587"
  ),
  "0.24.0" = c(
    "x86_64-linux"   = "6016527ebf062f47711042eb94edc7c5c4324c53b666a6d7638b22900f702489",
    "aarch64-macos"  = "e70bc0afc2c8f410dd615403b54f8ac256ea26b15c467f3d6d1024a243c27e44",
    "x86_64-macos"   = "d1f29bb661f117022f788f923018be7b573ccce4c61cf516d85c8edcbbab9f4f",
    "x86_64-windows" = "d50592951d05bcc95d58f4b86f950108c3546673c3c70e26b3fa22cd55aa47da"
  ),
  "0.23.0" = c(
    "x86_64-linux"   = "fdd4b1d34704e25fcce1c3ceb8c4e02b8542555824295c94ce42e81241287873",
    "aarch64-macos"  = "713d584375512cbf64d7107cd1d026e9b2d718cc58f116c9c62ae61108e735ef",
    "x86_64-macos"   = "4eb9d46573830a8de51ead3362b2153df0e495c6c128dba6ef85d20c6603358b",
    "x86_64-windows" = "c13b3b04735a048c17b1f406187b4622638a01f51b0e47def2fbe290c4372150"
  )
)

# The pinned SHA-256 for a version and platform; stops when there is none.
ga_pinned_checksum <- function(version, platform) {
  sums <- ga_checksums[[version]]
  expected <- if (is.null(sums)) NA_character_ else unname(sums[platform])
  if (is.na(expected)) {
    stop("No pinned checksum for engine ", version, " on ", platform, ". ",
         "Set GTFS_ANALYZER_BIN to an executable you built or downloaded yourself.",
         call. = FALSE)
  }
  expected
}

# Stops unless the file's SHA-256 equals `expected`. as.character() on openssl's
# digest keeps its "hash" class, and identical() never equals a classed value to
# a plain string even when the digits match, so the attributes are dropped first.
ga_verify_sha256 <- function(path, expected, label = basename(path)) {
  con <- file(path, open = "rb")
  on.exit(close(con), add = TRUE)
  actual <- as.character(openssl::sha256(con))
  attributes(actual) <- NULL
  actual <- tolower(actual)
  if (!identical(actual, tolower(unname(expected)))) {
    stop("Checksum mismatch for ", label, ": expected ", expected, ", got ",
         actual, ". The file was not installed.", call. = FALSE)
  }
  invisible(TRUE)
}

ga_release_url <- "https://github.com/ttezer/gtfs-analyzer/releases/download"

ga_platform <- function() {
  sys <- Sys.info()[["sysname"]]
  arch <- R.version$arch
  arch <- if (arch %in% c("aarch64", "arm64")) "aarch64" else
    if (arch %in% c("x86_64", "amd64")) "x86_64" else arch
  os <- switch(sys, Darwin = "macos", Linux = "linux", Windows = "windows", tolower(sys))
  paste(arch, os, sep = "-")
}

ga_exe_name <- function() {
  if (.Platform$OS.type == "windows") "gtfs-analyzer.exe" else "gtfs-analyzer"
}

ga_cache_root <- function() tools::R_user_dir("gtfsanalyzer", which = "cache")

ga_cache_dir <- function(version) file.path(ga_cache_root(), version)

# Removes cached engine versions not in `keep`. Only directories named like an
# engine version are touched. CRAN asks packages to clear outdated cache files.
ga_prune_cache <- function(keep, root = ga_cache_root()) {
  versions <- grep("^[0-9]+[.][0-9]+[.][0-9]+$",
                   list.dirs(root, full.names = FALSE, recursive = FALSE), value = TRUE)
  unlink(file.path(root, setdiff(versions, keep)), recursive = TRUE)
  invisible(NULL)
}

# download.file() with room for slow connections (R's default limit is 60
# seconds) and one readable error when the file cannot be fetched.
ga_download <- function(url, destfile) {
  old <- options(timeout = max(300, getOption("timeout")))
  on.exit(options(old), add = TRUE)
  reason <- NULL
  status <- tryCatch(
    withCallingHandlers(
      utils::download.file(url, destfile, mode = "wb", quiet = TRUE),
      warning = function(w) {
        reason <<- conditionMessage(w)
        invokeRestart("muffleWarning")
      }
    ),
    error = function(e) {
      if (is.null(reason)) reason <<- conditionMessage(e)
      1L
    }
  )
  if (status != 0L) {
    stop("Could not download ", url, ". Check the internet connection and try ",
         "again, or set GTFS_ANALYZER_BIN to an existing executable.",
         if (!is.null(reason)) paste0(" (", reason, ")"), call. = FALSE)
  }
  invisible(destfile)
}

#' Locate the GTFS Analyzer executable
#'
#' Looks, in order, at the `GTFS_ANALYZER_BIN` environment variable, the
#' `gtfsanalyzer.bin` option, the copy installed by [ga_install()] for the
#' pinned engine version, and finally `gtfs-analyzer` on the `PATH`.
#'
#' @param required If `TRUE`, signal an error when no executable is found.
#' @return The path to the executable, or `""` when none is found and
#'   `required` is `FALSE`.
#' @examples
#' ga_binary(required = FALSE)
#' @export
ga_binary <- function(required = TRUE) {
  candidates <- c(
    Sys.getenv("GTFS_ANALYZER_BIN", ""),
    getOption("gtfsanalyzer.bin", ""),
    file.path(ga_cache_dir(ga_engine_version), ga_exe_name()),
    unname(Sys.which("gtfs-analyzer"))
  )
  for (path in candidates) {
    if (nzchar(path) && file.exists(path)) return(normalizePath(path))
  }
  if (required) {
    stop("GTFS Analyzer executable not found. Run `ga_install()`, or set the ",
         "GTFS_ANALYZER_BIN environment variable to an existing executable.",
         call. = FALSE)
  }
  ""
}

#' Download and install the GTFS Analyzer executable
#'
#' Downloads the release archive for the current platform from GitHub,
#' verifies its SHA256 checksum against the value pinned in this package and
#' unpacks it into the user cache directory ([tools::R_user_dir()]). Nothing
#' is downloaded unless this function is called. Verification needs the
#' 'openssl' package; without it the function stops before downloading.
#'
#' Other engine versions in the cache are removed, except the version this
#' package release is pinned to.
#'
#' @param version Engine version to install. Only versions with a pinned
#'   checksum can be installed.
#' @param force Reinstall even if the executable is already present.
#' @return The path to the installed executable, invisibly.
#' @export
ga_install <- function(version = ga_engine_version, force = FALSE) {
  dest <- ga_cache_dir(version)
  exe <- file.path(dest, ga_exe_name())
  keep <- c(version, ga_engine_version)
  if (file.exists(exe) && !force) {
    ga_prune_cache(keep)
    return(invisible(exe))
  }

  if (!requireNamespace("openssl", quietly = TRUE)) {
    stop("Checksum verification needs the 'openssl' package. ",
         "Install 'openssl' and try again.",
         call. = FALSE)
  }
  platform <- ga_platform()
  expected <- ga_pinned_checksum(version, platform)

  asset <- paste0("gtfs-analyzer-", platform,
                  if (grepl("windows$", platform)) ".zip" else ".tar.gz")
  url <- paste(ga_release_url, paste0("v", version), asset, sep = "/")
  archive <- tempfile(fileext = if (grepl("windows$", platform)) ".zip" else ".tar.gz")
  on.exit(unlink(archive), add = TRUE)
  ga_download(url, archive)

  ga_verify_sha256(archive, expected, asset)

  dir.create(dest, recursive = TRUE, showWarnings = FALSE)
  if (grepl("windows$", platform)) {
    utils::unzip(archive, exdir = dest)
  } else {
    utils::untar(archive, exdir = dest)
    Sys.chmod(exe, mode = "0755")
  }
  if (!file.exists(exe)) stop("Archive did not contain ", ga_exe_name(), call. = FALSE)
  ga_prune_cache(keep)
  invisible(exe)
}
