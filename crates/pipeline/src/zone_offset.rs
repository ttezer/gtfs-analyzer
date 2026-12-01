//! UTC offset of an IANA zone at an instant, without linking chrono-tz's transition tables into
//! WASM builds (they add ~0.9 MB to each SDK binary). Native builds use chrono-tz; the WASM crate
//! installs a provider backed by the host's `Intl` at start-up. With no provider on WASM the
//! answer is `None` and callers stay silent.

use std::sync::OnceLock;

/// Offset in seconds east of UTC of `zone` at the Unix instant `utc_epoch_secs`.
pub type ZoneOffsetFn = fn(&str, i64) -> Option<i32>;

static PROVIDER: OnceLock<ZoneOffsetFn> = OnceLock::new();

/// Installs the offset provider (first call wins). Used by the WASM crate.
pub fn set_zone_offset_provider(f: ZoneOffsetFn) {
    let _ = PROVIDER.set(f);
}

pub fn zone_offset(zone: &str, utc_epoch_secs: i64) -> Option<i32> {
    if let Some(f) = PROVIDER.get() {
        return f(zone, utc_epoch_secs);
    }
    native_offset(zone, utc_epoch_secs)
}

#[cfg(not(target_family = "wasm"))]
fn native_offset(zone: &str, utc_epoch_secs: i64) -> Option<i32> {
    use chrono::{DateTime, Offset};
    let tz = zone.parse::<chrono_tz::Tz>().ok()?;
    let at = DateTime::from_timestamp(utc_epoch_secs, 0)?.with_timezone(&tz);
    Some(at.offset().fix().local_minus_utc())
}

#[cfg(target_family = "wasm")]
fn native_offset(_zone: &str, _utc_epoch_secs: i64) -> Option<i32> {
    None
}
