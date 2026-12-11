//! The date vocabulary of the records: the event-time types and the parsers
//! for dates the owner types.

use std::{fmt, str::FromStr};

use chrono::{Datelike, NaiveDate, NaiveDateTime, NaiveTime, Timelike};
use sea_orm::DeriveValueType;
use serde::{Deserialize, Serialize};

use crate::error::{DomainError, DomainResult};

const DAY: &str = "%Y-%m-%d";
const TIME: &str = "%Y-%m-%d %H:%M:%S";
const TIME_WITH_T: &str = "%Y-%m-%dT%H:%M:%S";
const MONTH: &str = "%Y-%m";
const YEAR: &str = "%Y";

/// When something happened, as far as the owner knows it: a calendar day, or
/// a date and time on the owner's own clock (no zone is recorded).
///
/// It is stored and serialized as `YYYY-MM-DD` or `YYYY-MM-DD HH:MM:SS`. It
/// also parses a `T` between the date and the time. A bare day orders before
/// any time on that day, which is the order of the stored text.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, DeriveValueType)]
#[sea_orm(value_type = "String")]
pub enum DayOrTime {
    Day(NaiveDate),
    Time(NaiveDateTime),
}

impl DayOrTime {
    /// The calendar date, whichever form the value has.
    #[must_use]
    pub fn day(self) -> NaiveDate {
        match self {
            Self::Day(day) => day,
            Self::Time(at) => at.date(),
        }
    }

    /// The moment the value stands for when it is ordered among times: its
    /// own time, or the last second of the day for a bare day. A service
    /// dated only to the day then reads as newer than that day's timed
    /// incidents, which fits "noticed it in the morning, fixed it that
    /// afternoon".
    #[must_use]
    pub fn or_end_of_day(self) -> NaiveDateTime {
        match self {
            Self::Day(day) => day.and_hms_opt(23, 59, 59).unwrap_or_default(),
            Self::Time(at) => at,
        }
    }

    fn time(self) -> Option<NaiveTime> {
        match self {
            Self::Day(_) => None,
            Self::Time(at) => Some(at.time()),
        }
    }
}

impl From<NaiveDate> for DayOrTime {
    fn from(day: NaiveDate) -> Self {
        Self::Day(day)
    }
}

impl Ord for DayOrTime {
    fn cmp(&self, other: &Self) -> std::cmp::Ordering {
        (self.day(), self.time()).cmp(&(other.day(), other.time()))
    }
}

impl PartialOrd for DayOrTime {
    fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(other))
    }
}

impl fmt::Display for DayOrTime {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Day(day) => write!(f, "{}", day.format(DAY)),
            Self::Time(at) => write!(f, "{}", at.format(TIME)),
        }
    }
}

/// The text is neither a zero-padded date nor a zero-padded date and time.
#[derive(Debug, thiserror::Error)]
#[error("not a date or a date and time")]
pub struct NotADayOrTime;

// The parser alone also takes `2026-1-5`, a leading space and a signed year,
// so a value counts only when it prints back as the text it came from.
fn canonical_day(value: &str) -> Option<NaiveDate> {
    NaiveDate::parse_from_str(value, DAY)
        .ok()
        .filter(|day| day.format(DAY).to_string() == value)
}

fn canonical_time(value: &str, format: &str) -> Option<NaiveDateTime> {
    NaiveDateTime::parse_from_str(value, format)
        .ok()
        .filter(|at| at.format(format).to_string() == value)
}

impl FromStr for DayOrTime {
    type Err = NotADayOrTime;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        canonical_day(value)
            .map(Self::Day)
            .or_else(|| canonical_time(value, TIME).map(Self::Time))
            .or_else(|| canonical_time(value, TIME_WITH_T).map(Self::Time))
            .ok_or(NotADayOrTime)
    }
}

impl Serialize for DayOrTime {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_str(self)
    }
}

impl<'de> Deserialize<'de> for DayOrTime {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let text = String::deserialize(deserializer)?;
        text.parse().map_err(serde::de::Error::custom)
    }
}

/// When an event happened, to the precision the owner knows it: an exact day
/// or date and time, a month, or a year.
///
/// It is stored and serialized as `YYYY-MM-DD HH:MM:SS`, `YYYY-MM-DD`,
/// `YYYY-MM` or `YYYY`, every part zero-padded. Build a month or a year with
/// [`EventDate::month_of`] or [`EventDate::year_of`], so one span has one
/// value.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, DeriveValueType)]
#[sea_orm(value_type = "String")]
pub enum EventDate {
    Exact(DayOrTime),
    /// A month, held as its first day.
    Month(NaiveDate),
    /// A year, held as its first day.
    Year(NaiveDate),
}

impl EventDate {
    /// The month that holds `day`.
    #[must_use]
    pub fn month_of(day: NaiveDate) -> Self {
        Self::Month(day - chrono::Days::new(u64::from(day.day0())))
    }

    /// The year that holds `day`.
    #[must_use]
    pub fn year_of(day: NaiveDate) -> Self {
        Self::Year(day - chrono::Days::new(u64::from(day.ordinal0())))
    }

    /// The first day of the span the value stands for. A day or a date and
    /// time gives its own day.
    #[must_use]
    pub fn first_day(self) -> NaiveDate {
        match self {
            Self::Exact(at) => at.day(),
            Self::Month(first) | Self::Year(first) => first,
        }
    }

    /// The last day of the span the value stands for. A day or a date and
    /// time gives its own day.
    #[must_use]
    pub fn last_day(self) -> NaiveDate {
        let months = match self {
            Self::Exact(at) => return at.day(),
            Self::Month(_) => 1,
            Self::Year(_) => 12,
        };
        // Only a span that ends on the last day chrono can hold has no next day.
        self.first_day()
            .checked_add_months(chrono::Months::new(months))
            .and_then(|next| next.pred_opt())
            .unwrap_or(NaiveDate::MAX)
    }

    /// The moment the value stands for when it is ordered among times: an
    /// exact value as [`DayOrTime::or_end_of_day`] gives it, and a month or a
    /// year as the last second of its last day, so a coarse date counts as
    /// the end of its span as a bare day counts as the end of its day.
    #[must_use]
    pub fn or_end_of_span(self) -> NaiveDateTime {
        match self {
            Self::Exact(at) => at.or_end_of_day(),
            Self::Month(_) | Self::Year(_) => DayOrTime::Day(self.last_day()).or_end_of_day(),
        }
    }
}

/// The key a newest-first list sorts a record's date by, in reverse: a date
/// counts as the end of its span ([`EventDate::or_end_of_span`]), and an
/// unknown date orders below every date, so it comes last.
#[must_use]
pub fn newest_first_key(at: Option<EventDate>) -> Option<NaiveDateTime> {
    at.map(EventDate::or_end_of_span)
}

impl From<DayOrTime> for EventDate {
    fn from(at: DayOrTime) -> Self {
        Self::Exact(at)
    }
}

impl From<NaiveDate> for EventDate {
    fn from(day: NaiveDate) -> Self {
        Self::Exact(DayOrTime::Day(day))
    }
}

impl fmt::Display for EventDate {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Exact(at) => at.fmt(f),
            Self::Month(day) => write!(f, "{}", day.format(MONTH)),
            Self::Year(day) => write!(f, "{}", day.format(YEAR)),
        }
    }
}

/// The text is none of the forms an [`EventDate`] takes.
#[derive(Debug, thiserror::Error)]
#[error("not a date, a date and time, a month or a year")]
pub struct NotAnEventDate;

// A month or a year is read as its first day and counts only when it prints
// back as the text it came from, as `canonical_day` requires of a day. The
// calendar has no year zero, so `0000` is refused.
fn canonical_span(value: &str, format: &str, first_day_suffix: &str) -> Option<NaiveDate> {
    NaiveDate::parse_from_str(&format!("{value}{first_day_suffix}"), DAY)
        .ok()
        .filter(|day| day.year() >= 1 && day.format(format).to_string() == value)
}

impl FromStr for EventDate {
    type Err = NotAnEventDate;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        value
            .parse::<DayOrTime>()
            .map(Self::Exact)
            .ok()
            .or_else(|| canonical_span(value, MONTH, "-01").map(Self::month_of))
            .or_else(|| canonical_span(value, YEAR, "-01-01").map(Self::year_of))
            .ok_or(NotAnEventDate)
    }
}

impl Serialize for EventDate {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_str(self)
    }
}

impl<'de> Deserialize<'de> for EventDate {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let text = String::deserialize(deserializer)?;
        text.parse().map_err(serde::de::Error::custom)
    }
}

/// The word that stands for a day nobody knows, wherever a date field
/// accepts one.
pub const UNKNOWN: &str = "unknown";

/// Reads a calendar date the owner typed for `field`.
///
/// # Errors
/// `Invalid` on `field` unless `value` is a real day written exactly
/// `YYYY-MM-DD`, with the month and day zero-padded.
pub fn parse_date(field: &str, value: &str) -> DomainResult<NaiveDate> {
    canonical_day(value)
        .ok_or_else(|| DomainError::invalid(field, "must be a date like 2027-05-01"))
}

/// Reads an event time the owner typed for `field`: a date (`YYYY-MM-DD`) or
/// a date and time (`YYYY-MM-DD HH:MM:SS`, or with a `T` between them).
///
/// # Errors
/// `Invalid` on `field` unless `value` is one of those forms with every part
/// zero-padded.
pub fn parse_day_or_time(field: &str, value: &str) -> DomainResult<DayOrTime> {
    value.parse().map_err(|NotADayOrTime| {
        DomainError::invalid(
            field,
            "must be a date like 2027-05-01 or a date and time like 2027-05-01 14:30:00",
        )
    })
}

/// Reads when an event happened as the owner typed it for `field`: a date
/// (`YYYY-MM-DD`), a date and time (`YYYY-MM-DD HH:MM:SS`, or with a `T`
/// between them), a month (`YYYY-MM`) or a year (`YYYY`).
///
/// # Errors
/// `Invalid` on `field` unless `value` is one of those forms with every part
/// zero-padded and names a real day, month or year.
pub fn parse_event_date(field: &str, value: &str) -> DomainResult<EventDate> {
    value
        .parse()
        .map_err(|NotAnEventDate| DomainError::invalid(field, EVENT_DATE_FORMS))
}

/// The forms [`parse_event_date`] takes, as its error states them.
pub const EVENT_DATE_FORMS: &str = "must be a date like 2027-05-01, a date and time like \
                                    2027-05-01 14:30:00, a month like 2027-05 or a year like 2027";

/// [`parse_date`] for a date the owner may leave out.
///
/// # Errors
/// As for [`parse_date`], when a value is present.
pub fn parse_optional_date<S: AsRef<str>>(
    field: &str,
    value: Option<S>,
) -> DomainResult<Option<NaiveDate>> {
    value.map(|v| parse_date(field, v.as_ref())).transpose()
}

/// [`parse_date`] for an edit to a date that can be cleared: `None` leaves the
/// stored date alone, `Some(None)` clears it and `Some(Some(text))` sets it.
///
/// # Errors
/// As for [`parse_date`], when a new value is present.
pub fn parse_date_change<S: AsRef<str>>(
    field: &str,
    value: Option<Option<S>>,
) -> DomainResult<Option<Option<NaiveDate>>> {
    value.map(|v| parse_optional_date(field, v)).transpose()
}

/// [`parse_day_or_time`] for an event time the owner may leave out.
///
/// # Errors
/// As for [`parse_day_or_time`], when a value is present.
pub fn parse_optional_day_or_time<S: AsRef<str>>(
    field: &str,
    value: Option<S>,
) -> DomainResult<Option<DayOrTime>> {
    value
        .map(|v| parse_day_or_time(field, v.as_ref()))
        .transpose()
}

/// The date and time on the server's clock, to the second, for an event time
/// the owner left out ("when the reading was taken").
#[must_use]
pub fn local_now() -> DayOrTime {
    let now = chrono::Local::now().naive_local();
    DayOrTime::Time(now.with_nanosecond(0).unwrap_or(now))
}

#[cfg(test)]
mod tests {
    use chrono::NaiveDate;

    use super::*;

    fn ymd(y: i32, m: u32, d: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(y, m, d).unwrap()
    }

    #[test]
    fn a_day_and_a_time_print_as_they_are_stored() {
        for text in ["2026-01-05", "2026-01-05 08:03:00"] {
            let parsed: DayOrTime = text.parse().unwrap();
            assert_eq!(parsed.to_string(), text);
        }
        assert_eq!(
            "2026-01-05".parse::<DayOrTime>().unwrap(),
            DayOrTime::Day(ymd(2026, 1, 5))
        );
    }

    #[test]
    fn a_t_between_date_and_time_prints_as_a_space() {
        let parsed: DayOrTime = "2026-01-05T08:03:00".parse().unwrap();
        assert_eq!(parsed.to_string(), "2026-01-05 08:03:00");
    }

    #[test]
    fn day_is_the_calendar_date_of_either_form() {
        for text in ["2026-01-05", "2026-01-05 23:59:59"] {
            assert_eq!(text.parse::<DayOrTime>().unwrap().day(), ymd(2026, 1, 5));
        }
    }

    #[test]
    fn a_bare_day_sorts_before_any_time_on_that_day_as_the_stored_text_does() {
        let mut texts = [
            "2026-01-06",
            "2026-01-05 00:00:00",
            "2026-01-05",
            "2026-01-05 08:00:00",
            "2026-01-04 23:00:00",
        ];
        let mut values: Vec<DayOrTime> = texts.iter().map(|t| t.parse().unwrap()).collect();
        values.sort();
        texts.sort_unstable();
        let printed: Vec<String> = values.iter().map(ToString::to_string).collect();
        assert_eq!(printed, texts);
    }

    #[test]
    fn json_is_the_stored_text() {
        let value: DayOrTime = "2026-01-05 08:03:00".parse().unwrap();
        let json = serde_json::to_string(&value).unwrap();
        assert_eq!(json, r#""2026-01-05 08:03:00""#);
        assert_eq!(serde_json::from_str::<DayOrTime>(&json).unwrap(), value);
    }

    #[test]
    fn parse_date_takes_only_a_zero_padded_real_day() {
        assert_eq!(parse_date("d", "2026-01-05").unwrap(), ymd(2026, 1, 5));
        for bad in [
            "2026-1-5",
            " 2026-01-05",
            "2026-01-05 ",
            "26-01-05",
            "+2026-01-05",
            "2026-02-30",
            "2026-01-05 08:03:00",
        ] {
            let err = parse_date("d", bad).unwrap_err().to_string();
            assert_eq!(err, "d: must be a date like 2027-05-01", "{bad:?}");
        }
    }

    #[test]
    fn parse_day_or_time_takes_only_zero_padded_forms() {
        for good in ["2026-01-05", "2026-01-05 08:03:00", "2026-01-05T08:03:00"] {
            parse_day_or_time("at", good).unwrap();
        }
        for bad in [
            "2026-1-5 8:3:0",
            "2026-01-05  08:03:00",
            "2026-01-05 8:03:00",
            "2026-01-05 25:00:00",
            "2026-02-30",
        ] {
            let err = parse_day_or_time("at", bad).unwrap_err().to_string();
            assert_eq!(
                err,
                "at: must be a date like 2027-05-01 or a date and time like 2027-05-01 14:30:00",
                "{bad:?}"
            );
        }
    }

    #[test]
    fn an_event_date_prints_as_it_is_stored() {
        for text in [
            "2026-01-05 08:03:00",
            "2026-01-05",
            "2026-01",
            "2026",
            "0001",
        ] {
            let parsed: EventDate = text.parse().unwrap();
            assert_eq!(parsed.to_string(), text);
            let json = serde_json::to_string(&parsed).unwrap();
            assert_eq!(json, format!("\"{text}\""));
            assert_eq!(serde_json::from_str::<EventDate>(&json).unwrap(), parsed);
        }
        assert_eq!(
            "2026-01".parse::<EventDate>().unwrap(),
            EventDate::month_of(ymd(2026, 1, 1))
        );
        assert_eq!(
            "2026-01-05".parse::<EventDate>().unwrap(),
            EventDate::from(ymd(2026, 1, 5))
        );
    }

    #[test]
    fn a_month_or_year_holding_any_day_prints_and_spans_the_same() {
        let month = EventDate::month_of(ymd(2024, 2, 17));
        assert_eq!(month.to_string(), "2024-02");
        assert_eq!(month.first_day(), ymd(2024, 2, 1));
        assert_eq!(month.last_day(), ymd(2024, 2, 29));
        let year = EventDate::year_of(ymd(2025, 6, 3));
        assert_eq!(year.to_string(), "2025");
        assert_eq!(year.first_day(), ymd(2025, 1, 1));
        assert_eq!(year.last_day(), ymd(2025, 12, 31));
    }

    #[test]
    fn two_days_of_one_month_or_year_give_one_value() {
        assert_eq!(
            EventDate::month_of(ymd(2024, 2, 17)),
            EventDate::month_of(ymd(2024, 2, 1))
        );
        assert_eq!(
            EventDate::month_of(ymd(2024, 2, 29)),
            "2024-02".parse().unwrap()
        );
        assert_eq!(
            EventDate::year_of(ymd(2025, 12, 31)),
            EventDate::year_of(ymd(2025, 1, 1))
        );
        assert_eq!(EventDate::year_of(ymd(2025, 6, 3)), "2025".parse().unwrap());
        assert_eq!(
            EventDate::month_of(ymd(2024, 2, 17)),
            EventDate::Month(ymd(2024, 2, 1))
        );
    }

    #[test]
    fn an_unknown_date_orders_below_every_date() {
        let key = |text: &str| newest_first_key(Some(text.parse().unwrap()));
        assert!(newest_first_key(None) < key("0001"));
        assert_eq!(key("2025-12"), key("2025-12-31"));
    }

    #[test]
    fn an_exact_event_date_spans_its_own_day() {
        let at: EventDate = "2026-01-05 08:03:00".parse().unwrap();
        assert_eq!(at.first_day(), ymd(2026, 1, 5));
        assert_eq!(at.last_day(), ymd(2026, 1, 5));
        assert_eq!(
            at.or_end_of_span(),
            ymd(2026, 1, 5).and_hms_opt(8, 3, 0).unwrap()
        );
        let day: EventDate = "2026-01-05".parse().unwrap();
        assert_eq!(
            day.or_end_of_span(),
            ymd(2026, 1, 5).and_hms_opt(23, 59, 59).unwrap()
        );
    }

    #[test]
    fn a_coarse_date_orders_as_the_end_of_its_span() {
        let end = |text: &str| text.parse::<EventDate>().unwrap().or_end_of_span();
        assert_eq!(
            end("2025-12"),
            ymd(2025, 12, 31).and_hms_opt(23, 59, 59).unwrap()
        );
        assert_eq!(end("2025"), end("2025-12-31"));
        assert!(end("2025-11") < end("2025-12-01"));
        assert!(end("2025-11") > end("2025-11-30 23:00:00"));
    }

    #[test]
    fn parse_event_date_refuses_unreal_and_unpadded_forms() {
        for good in [
            "2026-01-05",
            "2026-01-05 08:03:00",
            "2026-01-05T08:03:00",
            "2026-12",
            "2026",
        ] {
            parse_event_date("at", good).unwrap();
        }
        for bad in [
            "2026-13",
            "2026-00",
            "2026-1",
            "0000",
            "0000-01",
            "26",
            "+2026",
            " 2026",
            "2026 ",
            "12026",
            "2026-02-30",
            "unknown",
            "",
        ] {
            let err = parse_event_date("at", bad).unwrap_err().to_string();
            assert_eq!(
                err,
                "at: must be a date like 2027-05-01, a date and time like 2027-05-01 14:30:00, a \
                 month like 2027-05 or a year like 2027",
                "{bad:?}"
            );
        }
    }

    #[test]
    fn local_now_is_a_time_on_todays_date() {
        let now = local_now();
        assert!(matches!(now, DayOrTime::Time(_)));
        assert_eq!(now.to_string().len(), 19);
    }
}
