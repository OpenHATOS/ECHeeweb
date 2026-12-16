//! Resolve IANA 2026f names without consulting host files or environment.
//! Keep transition data separate from the primary identifier.
use super::*;
use jiff::{Timestamp, tz::TimeZone};

#[derive(Debug, Clone)]
pub(super) enum Zone {
    Named(&'static str, TimeZone),
    Fixed(String, i32),
}

impl Zone {
    pub(super) fn parse(raw: &str) -> Js<Self> {
        if !raw.is_ascii() {
            return Err(invalid());
        }
        if raw.starts_with(['+', '-']) {
            let pair = |s: &str| -> Js<i32> {
                if s.len() != 2 || !s.bytes().all(|b| b.is_ascii_digit()) {
                    return Err(invalid());
                }
                s.parse().map_err(|_| invalid())
            };
            let (hours, minutes) = match raw.len() {
                3 => (pair(&raw[1..])?, 0),
                5 => (pair(&raw[1..3])?, pair(&raw[3..])?),
                6 if raw.as_bytes()[3] == b':' => (pair(&raw[1..3])?, pair(&raw[4..])?),
                _ => return Err(invalid()),
            };
            if hours >= 24 || minutes >= 60 {
                return Err(invalid());
            }
            let negative = raw.starts_with('-') && (hours != 0 || minutes != 0);
            let sign = if negative { '-' } else { '+' };
            let seconds = hours * 3600 + minutes * 60;
            return Ok(Self::Fixed(
                format!("{sign}{hours:02}:{minutes:02}"),
                if negative { -seconds } else { seconds },
            ));
        }
        let (name, bytes) = jiff_tzdb::get(raw).ok_or_else(invalid)?;
        Ok(Self::Named(
            name,
            TimeZone::tzif(name, bytes).map_err(|_| Fault::Internal)?,
        ))
    }

    pub(super) fn primary_name(&self) -> &str {
        match self {
            Self::Named(name, _) => data::primary_zone(name),
            Self::Fixed(name, _) => name,
        }
    }

    pub(super) fn name(&self) -> &str {
        match self {
            Self::Named(name, _) => name,
            Self::Fixed(name, _) => name,
        }
    }

    pub(super) fn offset_seconds(&self, millis: i64) -> Js<i32> {
        match self {
            Self::Fixed(_, seconds) => Ok(*seconds),
            Self::Named(_, zone) => {
                // ECMAScript dates extend past Jiff's timestamp bounds. Use
                // pre-transition time in the distant past. In the far future
                // the recurring POSIX rules repeat every 400 Gregorian years.
                let instant = match Timestamp::from_millisecond(millis) {
                    Ok(t) => t,
                    Err(_) if millis < 0 => Timestamp::MIN,
                    Err(_) => {
                        const CYCLE: i64 = 146097 * 86400000;
                        const YEAR_2400: i64 = 13569465600000;
                        let equivalent = YEAR_2400 + (millis - YEAR_2400).rem_euclid(CYCLE);
                        Timestamp::from_millisecond(equivalent).map_err(|_| Fault::Internal)?
                    }
                };
                Ok(zone.to_offset(instant).seconds())
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn timezone_identifiers_and_transitions() {
        assert_eq!(jiff_tzdb::VERSION, "2026f");
        for id in data::TIME_ZONES {
            assert_eq!(Zone::parse(&id.to_ascii_lowercase()).unwrap().name(), *id);
        }
        for name in [
            "+00:60",
            "+24:00",
            "+04:00:00",
            "-0",
            "−01",
            "Asia/BaKu ",
            "CST",
        ] {
            assert!(Zone::parse(name).is_err(), "{name}");
        }
        assert_eq!(Zone::parse("-00").unwrap().name(), "+00:00");
        assert_eq!(
            Zone::parse("-0130").unwrap().offset_seconds(0).unwrap(),
            -5400
        );
        assert_eq!(
            Zone::parse("asia/calcutta").unwrap().name(),
            "Asia/Calcutta"
        );
        let ny = Zone::parse("America/New_York").unwrap();
        assert_eq!(ny.offset_seconds(1710053999999).unwrap(), -18000);
        assert_eq!(ny.offset_seconds(1710054000000).unwrap(), -14400);
        for t in [-8640000000000000, 8640000000000000] {
            assert!(ny.offset_seconds(t).is_ok());
        }
    }

    #[test]
    fn temporal_accepts_every_advertised_zone() {
        use timezone_provider::provider::TimeZoneProvider;
        let provider = crate::boacam::runtime::temporal::zone::provider();
        for &name in data::TIME_ZONES {
            let id = provider
                .get(name.to_ascii_lowercase().as_bytes())
                .unwrap_or_else(|e| panic!("{name}: {e:?}"));
            assert_eq!(provider.identifier(id).unwrap(), name);
            assert_eq!(provider.canonicalized(id).unwrap(), id, "{name}");
        }
    }

    #[test]
    fn country_links_resolve_to_primary_identifiers() {
        for (name, primary) in [
            ("Africa/Timbuktu", "Africa/Bamako"),
            ("America/Coral_Harbour", "America/Atikokan"),
            ("Atlantic/Jan_Mayen", "Arctic/Longyearbyen"),
        ] {
            assert_eq!(Zone::parse(name).unwrap().primary_name(), primary);
        }
    }
}
