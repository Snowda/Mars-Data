
use std::ops::RangeInclusive;

use astro::consts::SPEED_OF_LIGHT;
use astro::planet::{geocent_apprnt_ecl_coords, Planet};
use astro::time::{Date, CalType, julian_day};
use jiff::{SignedDuration, Timestamp, ZonedDateTime};
use jiff::civil::Time;
use jiff::tz::TimeZone;

// IAU 2012 astronomical unit (exact): converts the AU radius vector to metres before the c divide.
const AU_IN_METRES: f64 = 149_597_870_700.0;

const SECONDS_PER_DAY: f64 = 86_400.0;

// Earth-Mars distance, ~0.372 AU at perihelic opposition to ~2.683 AU at conjunction, widened for the astro approximation.
pub const EARTH_MARS_DISTANCE_AU: RangeInclusive<f64> = 0.35..=2.70;

#[must_use]
pub const fn light_time_secs(distance_au: f64) -> f64 {
    return distance_au * AU_IN_METRES / SPEED_OF_LIGHT;
}

// Every one-way delay mars_comms_delay can return lies in this band.
#[must_use]
pub const fn delay_band_secs() -> RangeInclusive<f64> {
    return light_time_secs(*EARTH_MARS_DISTANCE_AU.start())..=light_time_secs(*EARTH_MARS_DISTANCE_AU.end());
}

pub fn mars_comms_delay(start_time: Option<Timestamp>) -> f64 {
    let dt: Timestamp = start_time.unwrap_or_else(Timestamp::now);

    let civil: ZonedDateTime = dt.to_zoned_datetime(TimeZone::UTC);

    // Fold time-of-day into Meeus' decimal day so sub-day resolution is kept, not snapped to midnight.
    let since_midnight: SignedDuration = civil.time().duration_since(Time::midnight());
    let decimal_day: f64 = f64::from(civil.day()) + since_midnight.as_secs_f64() / SECONDS_PER_DAY;

    let gregorian: Date = Date{year: civil.year(), month: civil.month().cast_unsigned(),
        decimal_day, cal_type: CalType::Gregorian};
    let julian_day: f64 = julian_day(&gregorian);
    let (_, rad_vec_mars): (_, f64) = geocent_apprnt_ecl_coords(&Planet::Mars, julian_day);

    return light_time_secs(rad_vec_mars);
}

// The float constructor avoids a lossy float->int cast. Non-finite or out-of-range input falls back to zero.
// Extracted so tests can call it directly.
fn seconds_to_offset(seconds: f64) -> SignedDuration {
    return SignedDuration::try_from_secs_f64(seconds).unwrap_or(SignedDuration::ZERO);
}

pub fn mars_comms_return_delay(start_time: Option<Timestamp>) -> f64 { // TODO different return type
    let dt: Timestamp = start_time.unwrap_or_else(Timestamp::now);

    // Offset by the one-way delay AT the start time so the return leg is deterministic in dt.
    let one_way_seconds: f64 = mars_comms_delay(Some(dt));
    let return_offset: SignedDuration = seconds_to_offset(one_way_seconds);
    // Return trip delay computed from the time the signal reaches Mars.
    return mars_comms_delay(Some(dt + return_offset));
}

#[cfg(test)]
mod tests {
    use super::*;
    use jiff::Timestamp;

    // IAU light-time for one astronomical unit, and how close the AU/c formula must land on it.
    const LIGHT_TIME_FOR_ONE_AU_SECS: f64 = 499.004_783_836;
    const LIGHT_TIME_ABS_TOL_SECS: f64 = 1e-6;

    // Distinct dates must yield distinct distances. This proves the delay uses the timestamp.
    const DISTINCT_DATE_MIN_RATIO: f64 = 1.5;
    // The return leg advances the start by the one-way travel time. Mars barely moves in that time.
    // So the two delays differ, but by less than this relative tolerance (~6e-6).
    const RETURN_VS_ONE_WAY_REL_TOL: f64 = 1e-3;

    // Near opposition and near conjunction: Mars distance differs ~6x.
    fn opposition() -> Result<Timestamp, jiff::Error> {
        return "2020-10-13T00:00:00Z".parse();
    }

    fn conjunction() -> Result<Timestamp, jiff::Error> {
        return "2021-10-08T00:00:00Z".parse();
    }

    fn assert_in_physical_band(delay: f64) {
        let band: RangeInclusive<f64> = delay_band_secs();
        assert!(delay.is_finite(), "delay must be finite, got {delay:e}");
        assert!(band.contains(&delay), "delay {delay:e} outside physical Earth-Mars band {band:?}");
    }

    #[test]
    fn light_time_for_one_au_matches_the_iau_value() {
        let secs: f64 = light_time_secs(1.0);
        assert!(
            (secs - LIGHT_TIME_FOR_ONE_AU_SECS).abs() < LIGHT_TIME_ABS_TOL_SECS,
            "1 AU / c must be the IAU light-time {LIGHT_TIME_FOR_ONE_AU_SECS} s, got {secs}; wrong units on AU or c"
        );
    }

    #[test]
    fn delay_band_is_the_distance_band_in_light_seconds() {
        let band: RangeInclusive<f64> = delay_band_secs();
        assert_eq!(*band.start(), light_time_secs(*EARTH_MARS_DISTANCE_AU.start()));
        assert_eq!(*band.end(), light_time_secs(*EARTH_MARS_DISTANCE_AU.end()));
        assert!(band.start() < band.end(), "opposition must be nearer than conjunction");
    }

    #[test]
    fn delay_is_positive_and_in_physical_band() -> Result<(), jiff::Error> {
        let delay: f64 = mars_comms_delay(Some(opposition()?));

        assert!(delay > 0.0, "delay must be positive, got {delay:e}");
        assert_in_physical_band(delay);
        return Ok(());
    }

    #[test]
    fn delay_is_deterministic_for_fixed_timestamp() -> Result<(), jiff::Error> {
        let first: f64 = mars_comms_delay(Some(opposition()?));
        let second: f64 = mars_comms_delay(Some(opposition()?));

        assert_eq!(first, second, "same timestamp must produce identical delay");
        return Ok(());
    }

    #[test]
    fn delay_varies_with_date() -> Result<(), jiff::Error> {
        // Opposition is nearer and conjunction farther. Equal values would mean the delay ignores the timestamp.
        let near: f64 = mars_comms_delay(Some(opposition()?));
        let far: f64 = mars_comms_delay(Some(conjunction()?));

        assert!(
            far > near * DISTINCT_DATE_MIN_RATIO,
            "conjunction delay {far:e} should exceed opposition delay {near:e} by >{DISTINCT_DATE_MIN_RATIO}x"
        );
        assert_in_physical_band(near);
        assert_in_physical_band(far);
        return Ok(());
    }

    #[test]
    fn delay_none_defaults_to_now_and_stays_in_band() {
        // Covers the `unwrap_or_else(Timestamp::now)` branch. "now" is real geometry, so the delay stays in band.
        let delay: f64 = mars_comms_delay(None);

        assert!(delay > 0.0, "delay must be positive, got {delay:e}");
        assert_in_physical_band(delay);
    }

    #[test]
    fn return_delay_is_positive_and_in_physical_band() -> Result<(), jiff::Error> {
        let delay: f64 = mars_comms_return_delay(Some(opposition()?));

        assert!(delay > 0.0, "return delay must be positive, got {delay:e}");
        assert_in_physical_band(delay);
        return Ok(());
    }

    #[test]
    fn return_delay_is_close_to_but_distinct_from_one_way() -> Result<(), jiff::Error> {
        // The return leg advances the start by the one-way time, then computes the delay again.
        // The two are close but not equal. Equal values would mean the code drops the offset.
        let one_way: f64 = mars_comms_delay(Some(opposition()?));
        let round: f64 = mars_comms_return_delay(Some(opposition()?));

        assert_ne!(round, one_way, "return delay must reflect the applied one-way offset");
        let rel_diff: f64 = (round - one_way).abs() / one_way;
        assert!(
            rel_diff < RETURN_VS_ONE_WAY_REL_TOL,
            "return delay {round} should match one-way {one_way} within {RETURN_VS_ONE_WAY_REL_TOL} (rel diff {rel_diff:e})"
        );
        return Ok(());
    }

    #[test]
    fn delay_tracks_time_of_day_within_a_calendar_day() -> Result<(), jiff::Error> {
        // Midnight and noon on the same day must differ. Equal values would mean the code drops the time of day.
        let midnight: Timestamp = opposition()?;
        let noon: Timestamp = midnight.checked_add(SignedDuration::from_hours(12))?;

        let at_midnight: f64 = mars_comms_delay(Some(midnight));
        let at_noon: f64 = mars_comms_delay(Some(noon));

        assert_ne!(at_midnight, at_noon, "delay must change with time-of-day within a day");
        assert_in_physical_band(at_midnight);
        assert_in_physical_band(at_noon);
        return Ok(());
    }

    #[test]
    fn return_delay_is_deterministic_for_fixed_timestamp() -> Result<(), jiff::Error> {
        let first: f64 = mars_comms_return_delay(Some(opposition()?));
        let second: f64 = mars_comms_return_delay(Some(opposition()?));

        assert_eq!(first, second, "same timestamp must produce identical return delay");
        return Ok(());
    }

    #[test]
    fn return_delay_varies_with_date() -> Result<(), jiff::Error> {
        let near: f64 = mars_comms_return_delay(Some(opposition()?));
        let far: f64 = mars_comms_return_delay(Some(conjunction()?));

        assert!(
            far > near * DISTINCT_DATE_MIN_RATIO,
            "conjunction return delay {far:e} should exceed opposition {near:e} by >{DISTINCT_DATE_MIN_RATIO}x"
        );
        return Ok(());
    }

    #[test]
    fn return_delay_none_defaults_to_now_and_stays_in_band() {
        let delay: f64 = mars_comms_return_delay(None);

        assert!(delay > 0.0, "return delay must be positive, got {delay:e}");
        assert_in_physical_band(delay);
    }

    // Beyond i64::MAX seconds, so try_from_secs_f64 reports out-of-range.
    const OUT_OF_RANGE_SECONDS: f64 = 1e300;

    #[test]
    fn seconds_to_offset_maps_finite_positive() {
        let offset: SignedDuration = seconds_to_offset(208.5);

        assert_eq!(offset, SignedDuration::from_millis(208_500), "whole and fractional seconds preserved");
    }

    #[test]
    fn seconds_to_offset_maps_finite_negative() {
        // Negative finite values are in range, so they convert and do not reach the fallback.
        let offset: SignedDuration = seconds_to_offset(-3.0);

        assert_eq!(offset.as_secs(), -3, "negative finite input converts, not falls back");
    }

    #[test]
    fn seconds_to_offset_nan_falls_back_to_zero() {
        assert_eq!(seconds_to_offset(f64::NAN), SignedDuration::ZERO);
    }

    #[test]
    fn seconds_to_offset_infinities_fall_back_to_zero() {
        assert_eq!(seconds_to_offset(f64::INFINITY), SignedDuration::ZERO);
        assert_eq!(seconds_to_offset(f64::NEG_INFINITY), SignedDuration::ZERO);
    }

    #[test]
    fn seconds_to_offset_out_of_range_falls_back_to_zero() {
        assert_eq!(seconds_to_offset(OUT_OF_RANGE_SECONDS), SignedDuration::ZERO);
        assert_eq!(seconds_to_offset(-OUT_OF_RANGE_SECONDS), SignedDuration::ZERO);
    }
}
