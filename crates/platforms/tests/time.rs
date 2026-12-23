use super::*;

#[test]
fn seconds_since_1970_read_as_a_utc_date_and_time() {
    assert_eq!(rfc3339(0), "1970-01-01T00:00:00Z");
    assert_eq!(
        rfc3339(1_696_353_509),
        "2023-10-03T17:18:29Z",
        "the first release of FTB Presents Direwolf20 1.20"
    );
    assert_eq!(rfc3339(1_639_190_283), "2021-12-11T02:38:03Z", "an ATLauncher pack's published time");
}

#[test]
fn leap_days_and_the_ends_of_years_fall_on_the_right_day() {
    assert_eq!(rfc3339(951_782_400), "2000-02-29T00:00:00Z");
    assert_eq!(rfc3339(1_709_251_199), "2024-02-29T23:59:59Z");
    assert_eq!(rfc3339(1_709_251_200), "2024-03-01T00:00:00Z");
    assert_eq!(rfc3339(1_735_689_599), "2024-12-31T23:59:59Z");
    assert_eq!(rfc3339(4_102_444_800), "2100-01-01T00:00:00Z");
    assert_eq!(rfc3339(-1), "1969-12-31T23:59:59Z");
}
