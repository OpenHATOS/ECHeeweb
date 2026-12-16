//! Use the same bundled IANA database as Intl. No host zone files.
use jiff::{
    Timestamp,
    tz::{AmbiguousOffset, Offset, TimeZone},
};
use timezone_provider::{
    TimeZoneProviderError as Error,
    epoch_nanoseconds::EpochNanoseconds,
    provider::{
        CandidateEpochNanoseconds as Candidates, EpochNanosecondsAndOffset, GapEntryOffsets,
        IsoDateTime, NormalizedId, NormalizerAndResolver, ResolvedId, TimeZoneNormalizer,
        TimeZoneResolver, TransitionDirection, UtcOffsetSeconds,
    },
};
type Result<T> = std::result::Result<T, Error>;
pub(in super::super) fn provider() -> impl timezone_provider::provider::TimeZoneProvider {
    NormalizerAndResolver::<Normalizer, Resolver>::default()
}

#[derive(Default)]
struct Normalizer;
// Use the same database for names and offsets. An independent name
// index can omit valid entries (for example Factory in tzdata 2026f).
fn identifier(index: usize) -> Result<&'static str> {
    jiff_tzdb::available()
        .nth(index)
        .ok_or(Error::Range("Unknown zone"))
}

impl TimeZoneNormalizer for Normalizer {
    fn normalized(&self, name: &[u8]) -> Result<NormalizedId> {
        Resolver.get_id(name).map(|id| NormalizedId(id.0))
    }
    fn identifier(&self, id: NormalizedId) -> Result<&str> {
        identifier(id.0)
    }
    fn canonicalized(&self, id: NormalizedId) -> Result<NormalizedId> {
        let name = identifier(id.0)?;
        let primary = super::super::intl::primary_zone(name);
        if name == primary {
            Ok(id)
        } else {
            self.normalized(primary.as_bytes())
        }
    }
}

#[derive(Default)]
struct Resolver;
fn zone(id: ResolvedId) -> Result<TimeZone> {
    let (name, data) = jiff_tzdb::get(identifier(id.0)?).ok_or(Error::Range("Unknown zone"))?;
    TimeZone::tzif(name, data).map_err(|_| Error::Range("Invalid zone"))
}
// Future POSIX rules repeat after a full Gregorian cycle. Keep the shift
// separate so a candidate or transition retains its original epoch.
fn bounded(ns: i128) -> (Timestamp, i128) {
    if let Ok(ts) = Timestamp::from_nanosecond(ns) {
        return (ts, 0);
    }
    if ns < 0 {
        return (Timestamp::MIN, ns - Timestamp::MIN.as_nanosecond());
    }
    const BASE: i128 = 13569465600000000000;
    const CYCLE: i128 = 146097 * 86400 * 1_000_000_000;
    let mapped = BASE + (ns - BASE).rem_euclid(CYCLE);
    (
        Timestamp::from_nanosecond(mapped).unwrap_or(Timestamp::MAX),
        ns - mapped,
    )
}
fn seconds(offset: Offset) -> UtcOffsetSeconds {
    UtcOffsetSeconds(i64::from(offset.seconds()))
}
impl TimeZoneResolver for Resolver {
    fn get_id(&self, name: &[u8]) -> Result<ResolvedId> {
        jiff_tzdb::available()
            .position(|n| n.as_bytes().eq_ignore_ascii_case(name))
            .map(ResolvedId)
            .ok_or(Error::Range("Unknown zone"))
    }
    fn transition_nanoseconds_for_utc_epoch_nanoseconds(
        &self,
        id: ResolvedId,
        ns: i128,
    ) -> Result<UtcOffsetSeconds> {
        Ok(seconds(zone(id)?.to_offset(bounded(ns).0)))
    }
    fn candidate_nanoseconds_for_local_epoch_nanoseconds(
        &self,
        id: ResolvedId,
        local: IsoDateTime,
    ) -> Result<Candidates> {
        let tz = zone(id)?;
        let ns = local.as_nanoseconds().as_i128();
        let (ts, shift) = bounded(ns);
        let candidate = |offset: Offset| EpochNanosecondsAndOffset {
            ns: (ns - i128::from(offset.seconds()) * 1_000_000_000).into(),
            offset: seconds(offset),
        };
        let local = TimeZone::UTC.to_datetime(ts);
        Ok(match tz.to_ambiguous_timestamp(local).offset() {
            AmbiguousOffset::Unambiguous { offset } => Candidates::One(candidate(offset)),
            AmbiguousOffset::Fold { before, after } => {
                Candidates::Two([candidate(before), candidate(after)])
            }
            AmbiguousOffset::Gap { before, after } => {
                let earlier = Timestamp::from_nanosecond(candidate(after).ns.as_i128() - shift)
                    .map_err(|_| Error::InstantOutOfRange)?;
                let transition = tz
                    .following(earlier)
                    .next()
                    .ok_or(Error::Range("Missing time zone transition"))?;
                Candidates::Zero(GapEntryOffsets {
                    offset_before: seconds(before),
                    offset_after: seconds(after),
                    transition_epoch: (transition.timestamp().as_nanosecond() + shift).into(),
                })
            }
        })
    }
    fn get_time_zone_transition(
        &self,
        id: ResolvedId,
        ns: i128,
        direction: TransitionDirection,
    ) -> Result<Option<EpochNanoseconds>> {
        let tz = zone(id)?;
        let (ts, shift) = bounded(ns);
        // TZif also records changes to the abbreviation or DST flag
        // which leave the clock unchanged. Temporal skips those entries.
        let changes_offset = |t: &jiff::tz::TimeZoneTransition<'_>| {
            Timestamp::from_nanosecond(t.timestamp().as_nanosecond() - 1)
                .is_ok_and(|before| tz.to_offset(before) != t.offset())
        };
        let transition = match direction {
            TransitionDirection::Next => tz.following(ts).find(changes_offset),
            TransitionDirection::Previous => tz.preceding(ts).find(changes_offset),
        };
        let delta = if ns < 0 { 0 } else { shift };
        Ok(transition.map(|t| (t.timestamp().as_nanosecond() + delta).into()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn new_york_gap_and_fold() {
        let id = Resolver.get_id(b"America/New_York").unwrap();
        let local = |month, day, hour| IsoDateTime {
            year: 2024,
            month,
            day,
            hour,
            minute: 30,
            second: 0,
            millisecond: 0,
            microsecond: 0,
            nanosecond: 0,
        };
        let lookup = |dt| {
            Resolver
                .candidate_nanoseconds_for_local_epoch_nanoseconds(id, dt)
                .unwrap()
        };
        let Candidates::Zero(gap) = lookup(local(3, 10, 2)) else {
            panic!("expected spring gap")
        };
        assert_eq!(gap.offset_before.0, -18000);
        assert_eq!(gap.offset_after.0, -14400);
        assert_eq!(gap.transition_epoch.as_i128(), 1_710_054_000_000_000_000);
        let Candidates::Two([early, late]) = lookup(local(11, 3, 1)) else {
            panic!("expected autumn fold")
        };
        assert_eq!(late.ns.as_i128() - early.ns.as_i128(), 3_600_000_000_000);
        let transition = |at: EpochNanoseconds, direction| {
            Resolver
                .get_time_zone_transition(id, at.as_i128(), direction)
                .unwrap()
                .unwrap()
        };
        assert_eq!(
            transition(early.ns, TransitionDirection::Next),
            transition(late.ns, TransitionDirection::Previous)
        );
        assert!(matches!(lookup(local(11, 3, 3)), Candidates::One(_)));
    }
}
