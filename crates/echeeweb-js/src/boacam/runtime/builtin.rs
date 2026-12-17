//! Realm-local intrinsics. A constructor and its prototype are permanent
//! roots even when script code replaces the corresponding global property.
use super::*;

pub(super) const CONSTRUCTORS: &[(&str, &str, usize)] = &[
    ("Object", "Object.prototype", 1),
    (
        "Temporal.PlainMonthDay",
        "Temporal.PlainMonthDay.prototype",
        2,
    ),
    (
        "Temporal.PlainYearMonth",
        "Temporal.PlainYearMonth.prototype",
        2,
    ),
    ("Temporal.PlainDate", "Temporal.PlainDate.prototype", 3),
    ("Temporal.Duration", "Temporal.Duration.prototype", 0),
    ("Temporal.PlainTime", "Temporal.PlainTime.prototype", 0),
    (
        "Temporal.PlainDateTime",
        "Temporal.PlainDateTime.prototype",
        3,
    ),
    (
        "Temporal.ZonedDateTime",
        "Temporal.ZonedDateTime.prototype",
        2,
    ),
    ("Temporal.Instant", "Temporal.Instant.prototype", 1),
    ("Iterator", "Iterator.prototype", 0),
    ("Intl.Collator", "Intl.Collator.prototype", 0),
    ("Intl.Segmenter", "Intl.Segmenter.prototype", 0),
    ("Intl.DurationFormat", "Intl.DurationFormat.prototype", 0),
    ("Intl.DisplayNames", "Intl.DisplayNames.prototype", 2),
    ("Intl.ListFormat", "Intl.ListFormat.prototype", 0),
    (
        "Intl.RelativeTimeFormat",
        "Intl.RelativeTimeFormat.prototype",
        0,
    ),
    ("Intl.PluralRules", "Intl.PluralRules.prototype", 0),
    ("Intl.DateTimeFormat", "Intl.DateTimeFormat.prototype", 0),
    ("Intl.NumberFormat", "Intl.NumberFormat.prototype", 0),
    ("Intl.Locale", "Intl.Locale.prototype", 1),
    ("String", "String.prototype", 1),
    ("RegExp", "RegExp.prototype", 2),
    ("Date", "Date.prototype", 7),
    ("ShadowRealm", "ShadowRealm.prototype", 0),
    ("DisposableStack", "DisposableStack.prototype", 0),
    ("AsyncDisposableStack", "AsyncDisposableStack.prototype", 0),
    ("Number", "Number.prototype", 1),
    ("Boolean", "Boolean.prototype", 1),
    ("Error", "Error.prototype", 1),
    ("TypeError", "TypeError.prototype", 1),
    ("SyntaxError", "SyntaxError.prototype", 1),
    ("ReferenceError", "ReferenceError.prototype", 1),
    ("RangeError", "RangeError.prototype", 1),
    ("EvalError", "EvalError.prototype", 1),
    ("URIError", "URIError.prototype", 1),
    ("AggregateError", "AggregateError.prototype", 2),
    ("SuppressedError", "SuppressedError.prototype", 3),
    ("Symbol", "Symbol.prototype", 0),
    ("Promise", "Promise.prototype", 1),
    ("Map", "Map.prototype", 0),
    ("Set", "Set.prototype", 0),
    ("WeakMap", "WeakMap.prototype", 0),
    ("WeakSet", "WeakSet.prototype", 0),
    ("WeakRef", "WeakRef.prototype", 1),
    ("FinalizationRegistry", "FinalizationRegistry.prototype", 1),
    ("Function", "Function.prototype", 1),
    ("Array", "Array.prototype", 1),
    ("BigInt", "BigInt.prototype", 1),
    ("ArrayBuffer", "ArrayBuffer.prototype", 1),
    ("SharedArrayBuffer", "SharedArrayBuffer.prototype", 1),
    ("DataView", "DataView.prototype", 1),
    ("Int8Array", "Int8Array.prototype", 3),
    ("Uint8Array", "Uint8Array.prototype", 3),
    ("Uint8ClampedArray", "Uint8ClampedArray.prototype", 3),
    ("Int16Array", "Int16Array.prototype", 3),
    ("Uint16Array", "Uint16Array.prototype", 3),
    ("Int32Array", "Int32Array.prototype", 3),
    ("Uint32Array", "Uint32Array.prototype", 3),
    ("Float16Array", "Float16Array.prototype", 3),
    ("Float32Array", "Float32Array.prototype", 3),
    ("Float64Array", "Float64Array.prototype", 3),
    ("BigInt64Array", "BigInt64Array.prototype", 3),
    ("BigUint64Array", "BigUint64Array.prototype", 3),
];
const NAMESPACES: &[&str] = &["Reflect", "Math", "JSON", "Atomics", "Intl", "Temporal"];
const METHODS: &[(&str, usize)] = &[
    ("Intl.Segmenter.supportedLocalesOf", 1),
    ("Intl.Segmenter.prototype.segment", 1),
    ("Intl.Segmenter.prototype.resolvedOptions", 0),
    ("Segments.prototype.containing", 1),
    ("SegmentIterator.prototype.next", 0),
    ("Intl.DurationFormat.supportedLocalesOf", 1),
    ("Intl.DurationFormat.prototype.format", 1),
    ("Intl.DurationFormat.prototype.formatToParts", 1),
    ("Intl.DurationFormat.prototype.resolvedOptions", 0),
    ("Intl.DisplayNames.supportedLocalesOf", 1),
    ("Intl.DisplayNames.prototype.of", 1),
    ("Intl.DisplayNames.prototype.resolvedOptions", 0),
    ("Intl.ListFormat.prototype.format", 1),
    ("Intl.RelativeTimeFormat.prototype.format", 2),
    ("Intl.ListFormat.prototype.formatToParts", 1),
    ("Intl.RelativeTimeFormat.prototype.formatToParts", 2),
    ("Intl.ListFormat.prototype.resolvedOptions", 0),
    ("Intl.RelativeTimeFormat.prototype.resolvedOptions", 0),
    ("Intl.ListFormat.supportedLocalesOf", 1),
    ("Intl.RelativeTimeFormat.supportedLocalesOf", 1),
    ("Intl.PluralRules.prototype.select", 1),
    ("Intl.PluralRules.prototype.selectRange", 2),
    ("Intl.PluralRules.prototype.resolvedOptions", 0),
    ("Intl.PluralRules.supportedLocalesOf", 1),
    ("Intl.DateTimeFormat.prototype.format", 0),
    ("Intl.NumberFormat.prototype.format", 0),
    ("Intl.DateTimeFormat.prototype.formatToParts", 1),
    ("Intl.NumberFormat.prototype.formatToParts", 1),
    ("Intl.DateTimeFormat.prototype.formatRange", 2),
    ("Intl.NumberFormat.prototype.formatRange", 2),
    ("Intl.DateTimeFormat.prototype.formatRangeToParts", 2),
    ("Intl.NumberFormat.prototype.formatRangeToParts", 2),
    ("Intl.DateTimeFormat.prototype.resolvedOptions", 0),
    ("Intl.NumberFormat.prototype.resolvedOptions", 0),
    ("Intl.DateTimeFormat.supportedLocalesOf", 1),
    ("Intl.NumberFormat.supportedLocalesOf", 1),
    ("Number.prototype.toLocaleString", 0),
    ("BigInt.prototype.toLocaleString", 0),
    ("Intl.Collator.prototype.compare", 0),
    ("Intl.Collator.prototype.resolvedOptions", 0),
    ("Intl.Collator.supportedLocalesOf", 1),
    ("String.prototype.localeCompare", 1),
    ("Intl.getCanonicalLocales", 1),
    ("Intl.supportedValuesOf", 1),
    ("Intl.Locale.prototype.getCalendars", 0),
    ("Intl.Locale.prototype.getCollations", 0),
    ("Intl.Locale.prototype.getHourCycles", 0),
    ("Intl.Locale.prototype.getNumberingSystems", 0),
    ("Intl.Locale.prototype.getTextInfo", 0),
    ("Intl.Locale.prototype.getTimeZones", 0),
    ("Intl.Locale.prototype.getWeekInfo", 0),
    ("Intl.Locale.prototype.toString", 0),
    ("Intl.Locale.prototype.maximize", 0),
    ("Intl.Locale.prototype.minimize", 0),
    ("Intl.Locale.prototype.baseName", 0),
    ("Intl.Locale.prototype.language", 0),
    ("Intl.Locale.prototype.script", 0),
    ("Intl.Locale.prototype.region", 0),
    ("Intl.Locale.prototype.variants", 0),
    ("Intl.Locale.prototype.calendar", 0),
    ("Intl.Locale.prototype.collation", 0),
    ("Intl.Locale.prototype.firstDayOfWeek", 0),
    ("Intl.Locale.prototype.hourCycle", 0),
    ("Intl.Locale.prototype.caseFirst", 0),
    ("Intl.Locale.prototype.numeric", 0),
    ("Intl.Locale.prototype.numberingSystem", 0),
    ("Atomics.add", 3),
    ("Atomics.and", 3),
    ("Atomics.compareExchange", 4),
    ("Atomics.exchange", 3),
    ("Atomics.isLockFree", 1),
    ("Atomics.load", 2),
    ("Atomics.notify", 3),
    ("Atomics.or", 3),
    ("Atomics.pause", 0),
    ("Atomics.store", 3),
    ("Atomics.sub", 3),
    ("Atomics.wait", 4),
    ("Atomics.waitAsync", 4),
    ("Atomics.xor", 3),
    ("JSON.parse", 2),
    ("JSON.stringify", 3),
    ("JSON.rawJSON", 1),
    ("JSON.isRawJSON", 1),
    ("Math.abs", 1),
    ("Math.acos", 1),
    ("Math.acosh", 1),
    ("Math.asin", 1),
    ("Math.asinh", 1),
    ("Math.atan", 1),
    ("Math.atanh", 1),
    ("Math.atan2", 2),
    ("Math.ceil", 1),
    ("Math.cbrt", 1),
    ("Math.clz32", 1),
    ("Math.cos", 1),
    ("Math.cosh", 1),
    ("Math.exp", 1),
    ("Math.expm1", 1),
    ("Math.floor", 1),
    ("Math.fround", 1),
    ("Math.f16round", 1),
    ("Math.hypot", 2),
    ("Math.imul", 2),
    ("Math.log", 1),
    ("Math.log1p", 1),
    ("Math.log2", 1),
    ("Math.log10", 1),
    ("Math.max", 2),
    ("Math.min", 2),
    ("Math.pow", 2),
    ("Math.random", 0),
    ("Math.round", 1),
    ("Math.sign", 1),
    ("Math.sin", 1),
    ("Math.sinh", 1),
    ("Math.sqrt", 1),
    ("Math.sumPrecise", 1),
    ("Math.tan", 1),
    ("Math.tanh", 1),
    ("Math.trunc", 1),
    ("Date.now", 0),
    ("Date.UTC", 7),
    ("Date.parse", 1),
    ("Date.prototype.toLocaleString", 0),
    ("Date.prototype.toLocaleDateString", 0),
    ("Date.prototype.toLocaleTimeString", 0),
    ("Date.prototype.getTime", 0),
    ("Date.prototype.valueOf", 0),
    ("Date.prototype.toTemporalInstant", 0),
    ("Temporal.Instant.fromEpochMilliseconds", 1),
    ("Temporal.Instant.fromEpochNanoseconds", 1),
    ("Temporal.ZonedDateTime.from", 1),
    ("Temporal.PlainMonthDay.prototype.calendarId", 0),
    ("Temporal.PlainMonthDay.prototype.monthCode", 0),
    ("Temporal.PlainMonthDay.prototype.day", 0),
    ("Temporal.PlainYearMonth.prototype.calendarId", 0),
    ("Temporal.PlainYearMonth.prototype.monthCode", 0),
    ("Temporal.PlainYearMonth.prototype.year", 0),
    ("Temporal.PlainYearMonth.prototype.month", 0),
    ("Temporal.PlainYearMonth.prototype.era", 0),
    ("Temporal.PlainYearMonth.prototype.eraYear", 0),
    ("Temporal.PlainYearMonth.prototype.daysInMonth", 0),
    ("Temporal.PlainYearMonth.prototype.daysInYear", 0),
    ("Temporal.PlainYearMonth.prototype.monthsInYear", 0),
    ("Temporal.PlainYearMonth.prototype.inLeapYear", 0),
    ("Temporal.PlainYearMonth.compare", 2),
    ("Temporal.PlainMonthDay.prototype.equals", 1),
    ("Temporal.PlainMonthDay.prototype.with", 1),
    ("Temporal.PlainMonthDay.prototype.toPlainDate", 1),
    ("Temporal.PlainMonthDay.prototype.toLocaleString", 0),
    ("Temporal.PlainMonthDay.prototype.valueOf", 0),
    ("Temporal.PlainYearMonth.prototype.equals", 1),
    ("Temporal.PlainYearMonth.prototype.with", 1),
    ("Temporal.PlainYearMonth.prototype.toPlainDate", 1),
    ("Temporal.PlainYearMonth.prototype.add", 1),
    ("Temporal.PlainYearMonth.prototype.subtract", 1),
    ("Temporal.PlainYearMonth.prototype.since", 1),
    ("Temporal.PlainYearMonth.prototype.until", 1),
    ("Temporal.PlainYearMonth.prototype.toLocaleString", 0),
    ("Temporal.PlainYearMonth.prototype.valueOf", 0),
    ("Temporal.PlainYearMonth.from", 1),
    ("Temporal.PlainMonthDay.from", 1),
    ("Temporal.Now.instant", 0),
    ("Temporal.Now.plainDateTimeISO", 0),
    ("Temporal.Now.plainDateISO", 0),
    ("Temporal.Now.plainTimeISO", 0),
    ("Temporal.Now.timeZoneId", 0),
    ("Temporal.Now.zonedDateTimeISO", 0),
    ("Temporal.PlainDateTime.compare", 2),
    ("Temporal.PlainDateTime.prototype.add", 1),
    ("Temporal.PlainDateTime.prototype.subtract", 1),
    ("Temporal.PlainDateTime.prototype.since", 1),
    ("Temporal.PlainDateTime.prototype.until", 1),
    ("Temporal.PlainDateTime.prototype.withCalendar", 1),
    ("Temporal.PlainDateTime.prototype.round", 1),
    ("Temporal.PlainDateTime.prototype.with", 1),
    ("Temporal.PlainDateTime.prototype.valueOf", 0),
    ("Temporal.PlainDateTime.prototype.withPlainTime", 0),
    ("Temporal.PlainDateTime.prototype.toPlainDate", 0),
    ("Temporal.PlainDateTime.prototype.toPlainTime", 0),
    ("Temporal.ZonedDateTime.compare", 2),
    ("Temporal.ZonedDateTime.prototype.add", 1),
    ("Temporal.ZonedDateTime.prototype.subtract", 1),
    ("Temporal.ZonedDateTime.prototype.since", 1),
    ("Temporal.ZonedDateTime.prototype.until", 1),
    ("Temporal.ZonedDateTime.prototype.with", 1),
    ("Temporal.ZonedDateTime.prototype.getTimeZoneTransition", 1),
    ("Temporal.ZonedDateTime.prototype.toLocaleString", 0),
    ("Temporal.ZonedDateTime.prototype.withCalendar", 1),
    ("Temporal.ZonedDateTime.prototype.round", 1),
    ("Temporal.ZonedDateTime.prototype.withTimeZone", 1),
    ("Temporal.ZonedDateTime.prototype.valueOf", 0),
    ("Temporal.ZonedDateTime.prototype.withPlainTime", 0),
    ("Temporal.ZonedDateTime.prototype.toPlainDate", 0),
    ("Temporal.ZonedDateTime.prototype.toPlainTime", 0),
    ("Temporal.ZonedDateTime.prototype.startOfDay", 0),
    ("Temporal.ZonedDateTime.prototype.hoursInDay", 0),
    ("Temporal.ZonedDateTime.prototype.toPlainDateTime", 0),
    ("Temporal.PlainTime.compare", 2),
    ("Temporal.PlainTime.prototype.add", 1),
    ("Temporal.PlainTime.prototype.subtract", 1),
    ("Temporal.PlainTime.prototype.equals", 1),
    ("Temporal.PlainTime.prototype.since", 1),
    ("Temporal.PlainTime.prototype.until", 1),
    ("Temporal.PlainTime.prototype.with", 1),
    ("Temporal.PlainTime.prototype.round", 1),
    ("Temporal.PlainTime.prototype.toJSON", 0),
    ("Temporal.PlainTime.prototype.toString", 0),
    ("Temporal.PlainTime.prototype.toLocaleString", 0),
    ("Temporal.PlainTime.prototype.valueOf", 0),
    ("Temporal.PlainTime.from", 1),
    ("Temporal.PlainDateTime.from", 1),
    ("Temporal.ZonedDateTime.prototype.equals", 1),
    ("Temporal.PlainDateTime.prototype.equals", 1),
    ("Temporal.PlainDateTime.prototype.toZonedDateTime", 1),
    ("Temporal.ZonedDateTime.prototype.toString", 0),
    ("Temporal.ZonedDateTime.prototype.toJSON", 0),
    ("Temporal.PlainDateTime.prototype.toString", 0),
    ("Temporal.PlainDateTime.prototype.toJSON", 0),
    ("Temporal.PlainMonthDay.prototype.toString", 0),
    ("Temporal.PlainMonthDay.prototype.toJSON", 0),
    ("Temporal.PlainYearMonth.prototype.toString", 0),
    ("Temporal.PlainYearMonth.prototype.toJSON", 0),
    ("Temporal.PlainDate.compare", 2),
    ("Temporal.PlainDate.prototype.add", 1),
    ("Temporal.PlainDate.prototype.subtract", 1),
    ("Temporal.PlainDate.prototype.equals", 1),
    ("Temporal.PlainDate.prototype.since", 1),
    ("Temporal.PlainDate.prototype.until", 1),
    ("Temporal.PlainDate.prototype.with", 1),
    ("Temporal.PlainDate.prototype.withCalendar", 1),
    ("Temporal.PlainDate.prototype.toZonedDateTime", 1),
    ("Temporal.PlainDate.prototype.toJSON", 0),
    ("Temporal.PlainDate.prototype.toString", 0),
    ("Temporal.PlainDateTime.prototype.toLocaleString", 0),
    ("Temporal.PlainDate.prototype.toLocaleString", 0),
    ("Temporal.PlainDate.prototype.valueOf", 0),
    ("Temporal.PlainDate.prototype.toPlainDateTime", 0),
    ("Temporal.PlainDate.prototype.toPlainMonthDay", 0),
    ("Temporal.PlainDate.prototype.toPlainYearMonth", 0),
    ("Temporal.PlainDate.from", 1),
    ("Temporal.Duration.from", 1),
    ("Temporal.Duration.compare", 2),
    ("Temporal.Duration.prototype.add", 1),
    ("Temporal.Duration.prototype.subtract", 1),
    ("Temporal.Duration.prototype.negated", 0),
    ("Temporal.Duration.prototype.abs", 0),
    ("Temporal.PlainDate.prototype.year", 0),
    ("Temporal.PlainDate.prototype.month", 0),
    ("Temporal.PlainDate.prototype.day", 0),
    ("Temporal.PlainDate.prototype.calendarId", 0),
    ("Temporal.PlainDate.prototype.monthCode", 0),
    ("Temporal.PlainDate.prototype.era", 0),
    ("Temporal.PlainDate.prototype.eraYear", 0),
    ("Temporal.PlainDate.prototype.dayOfWeek", 0),
    ("Temporal.PlainDate.prototype.dayOfYear", 0),
    ("Temporal.PlainDate.prototype.weekOfYear", 0),
    ("Temporal.PlainDate.prototype.yearOfWeek", 0),
    ("Temporal.PlainDate.prototype.daysInWeek", 0),
    ("Temporal.PlainDate.prototype.daysInMonth", 0),
    ("Temporal.PlainDate.prototype.daysInYear", 0),
    ("Temporal.PlainDate.prototype.monthsInYear", 0),
    ("Temporal.PlainDate.prototype.inLeapYear", 0),
    ("Temporal.Duration.prototype.with", 1),
    ("Temporal.Duration.prototype.round", 1),
    ("Temporal.Duration.prototype.total", 1),
    ("Temporal.Duration.prototype.toString", 0),
    ("Temporal.Duration.prototype.toJSON", 0),
    ("Temporal.Duration.prototype.toLocaleString", 0),
    ("Temporal.Duration.prototype.valueOf", 0),
    ("Temporal.Duration.prototype.years", 0),
    ("Temporal.Duration.prototype.months", 0),
    ("Temporal.Duration.prototype.weeks", 0),
    ("Temporal.Duration.prototype.days", 0),
    ("Temporal.Duration.prototype.hours", 0),
    ("Temporal.Duration.prototype.minutes", 0),
    ("Temporal.Duration.prototype.seconds", 0),
    ("Temporal.Duration.prototype.milliseconds", 0),
    ("Temporal.Duration.prototype.microseconds", 0),
    ("Temporal.Duration.prototype.nanoseconds", 0),
    ("Temporal.Duration.prototype.sign", 0),
    ("Temporal.Duration.prototype.blank", 0),
    ("Temporal.PlainTime.prototype.hour", 0),
    ("Temporal.PlainTime.prototype.minute", 0),
    ("Temporal.PlainTime.prototype.second", 0),
    ("Temporal.PlainTime.prototype.millisecond", 0),
    ("Temporal.PlainTime.prototype.microsecond", 0),
    ("Temporal.PlainTime.prototype.nanosecond", 0),
    ("Temporal.PlainDateTime.prototype.hour", 0),
    ("Temporal.PlainDateTime.prototype.minute", 0),
    ("Temporal.PlainDateTime.prototype.second", 0),
    ("Temporal.PlainDateTime.prototype.millisecond", 0),
    ("Temporal.PlainDateTime.prototype.microsecond", 0),
    ("Temporal.PlainDateTime.prototype.nanosecond", 0),
    ("Temporal.PlainDateTime.prototype.year", 0),
    ("Temporal.PlainDateTime.prototype.month", 0),
    ("Temporal.PlainDateTime.prototype.day", 0),
    ("Temporal.PlainDateTime.prototype.calendarId", 0),
    ("Temporal.PlainDateTime.prototype.monthCode", 0),
    ("Temporal.PlainDateTime.prototype.era", 0),
    ("Temporal.PlainDateTime.prototype.eraYear", 0),
    ("Temporal.PlainDateTime.prototype.dayOfWeek", 0),
    ("Temporal.PlainDateTime.prototype.dayOfYear", 0),
    ("Temporal.PlainDateTime.prototype.weekOfYear", 0),
    ("Temporal.PlainDateTime.prototype.yearOfWeek", 0),
    ("Temporal.PlainDateTime.prototype.daysInWeek", 0),
    ("Temporal.PlainDateTime.prototype.daysInMonth", 0),
    ("Temporal.PlainDateTime.prototype.daysInYear", 0),
    ("Temporal.PlainDateTime.prototype.monthsInYear", 0),
    ("Temporal.PlainDateTime.prototype.inLeapYear", 0),
    ("Temporal.ZonedDateTime.prototype.hour", 0),
    ("Temporal.ZonedDateTime.prototype.minute", 0),
    ("Temporal.ZonedDateTime.prototype.second", 0),
    ("Temporal.ZonedDateTime.prototype.millisecond", 0),
    ("Temporal.ZonedDateTime.prototype.microsecond", 0),
    ("Temporal.ZonedDateTime.prototype.nanosecond", 0),
    ("Temporal.ZonedDateTime.prototype.year", 0),
    ("Temporal.ZonedDateTime.prototype.month", 0),
    ("Temporal.ZonedDateTime.prototype.day", 0),
    ("Temporal.ZonedDateTime.prototype.calendarId", 0),
    ("Temporal.ZonedDateTime.prototype.monthCode", 0),
    ("Temporal.ZonedDateTime.prototype.era", 0),
    ("Temporal.ZonedDateTime.prototype.eraYear", 0),
    ("Temporal.ZonedDateTime.prototype.dayOfWeek", 0),
    ("Temporal.ZonedDateTime.prototype.dayOfYear", 0),
    ("Temporal.ZonedDateTime.prototype.weekOfYear", 0),
    ("Temporal.ZonedDateTime.prototype.yearOfWeek", 0),
    ("Temporal.ZonedDateTime.prototype.daysInWeek", 0),
    ("Temporal.ZonedDateTime.prototype.daysInMonth", 0),
    ("Temporal.ZonedDateTime.prototype.daysInYear", 0),
    ("Temporal.ZonedDateTime.prototype.monthsInYear", 0),
    ("Temporal.ZonedDateTime.prototype.inLeapYear", 0),
    ("Temporal.ZonedDateTime.prototype.timeZoneId", 0),
    ("Temporal.ZonedDateTime.prototype.epochMilliseconds", 0),
    ("Temporal.ZonedDateTime.prototype.epochNanoseconds", 0),
    ("Temporal.ZonedDateTime.prototype.offset", 0),
    ("Temporal.ZonedDateTime.prototype.offsetNanoseconds", 0),
    ("Temporal.Instant.prototype.toZonedDateTimeISO", 1),
    ("Temporal.ZonedDateTime.prototype.toInstant", 0),
    ("Temporal.Instant.from", 1),
    ("Temporal.Instant.compare", 2),
    ("Temporal.Instant.prototype.epochMilliseconds", 0),
    ("Temporal.Instant.prototype.epochNanoseconds", 0),
    ("Temporal.Instant.prototype.valueOf", 0),
    ("Temporal.Instant.prototype.equals", 1),
    ("Temporal.Instant.prototype.add", 1),
    ("Temporal.Instant.prototype.subtract", 1),
    ("Temporal.Instant.prototype.since", 1),
    ("Temporal.Instant.prototype.until", 1),
    ("Temporal.Instant.prototype.round", 1),
    ("Temporal.Instant.prototype.toString", 0),
    ("Temporal.Instant.prototype.toLocaleString", 0),
    ("Temporal.Instant.prototype.toJSON", 0),
    ("Date.prototype.toISOString", 0),
    ("Date.prototype.toUTCString", 0),
    ("Date.prototype.toString", 0),
    ("Date.prototype.toDateString", 0),
    ("Date.prototype.toTimeString", 0),
    ("Date.prototype.getTimezoneOffset", 0),
    ("Date.prototype.toJSON", 1),
    ("Date.prototype.setTime", 1),
    ("Date.prototype.getFullYear", 0),
    ("Date.prototype.setFullYear", 3),
    ("Date.prototype.getMonth", 0),
    ("Date.prototype.setMonth", 2),
    ("Date.prototype.getDate", 0),
    ("Date.prototype.setDate", 1),
    ("Date.prototype.getDay", 0),
    ("Date.prototype.getHours", 0),
    ("Date.prototype.setHours", 4),
    ("Date.prototype.getMinutes", 0),
    ("Date.prototype.setMinutes", 3),
    ("Date.prototype.getSeconds", 0),
    ("Date.prototype.setSeconds", 2),
    ("Date.prototype.getMilliseconds", 0),
    ("Date.prototype.setMilliseconds", 1),
    ("Date.prototype.getUTCFullYear", 0),
    ("Date.prototype.setUTCFullYear", 3),
    ("Date.prototype.getUTCMonth", 0),
    ("Date.prototype.setUTCMonth", 2),
    ("Date.prototype.getUTCDate", 0),
    ("Date.prototype.setUTCDate", 1),
    ("Date.prototype.getUTCDay", 0),
    ("Date.prototype.getUTCHours", 0),
    ("Date.prototype.setUTCHours", 4),
    ("Date.prototype.getUTCMinutes", 0),
    ("Date.prototype.setUTCMinutes", 3),
    ("Date.prototype.getUTCSeconds", 0),
    ("Date.prototype.setUTCSeconds", 2),
    ("Date.prototype.getUTCMilliseconds", 0),
    ("Date.prototype.setUTCMilliseconds", 1),
    ("RegExp.escape", 1),
    ("RegExp.prototype.exec", 1),
    ("RegExp.prototype.test", 1),
    ("RegExp.prototype.toString", 0),
    ("RegExp.prototype.flags", 0),
    ("RegExp.prototype.source", 0),
    ("RegExp.prototype.dotAll", 0),
    ("RegExp.prototype.global", 0),
    ("RegExp.prototype.hasIndices", 0),
    ("RegExp.prototype.ignoreCase", 0),
    ("RegExp.prototype.multiline", 0),
    ("RegExp.prototype.sticky", 0),
    ("RegExp.prototype.unicode", 0),
    ("RegExp.prototype.unicodeSets", 0),
    ("String.fromCharCode", 1),
    ("String.fromCodePoint", 1),
    ("String.raw", 1),
    ("String.prototype.toString", 0),
    ("String.prototype.valueOf", 0),
    ("String.prototype.trim", 0),
    ("String.prototype.trimStart", 0),
    ("String.prototype.trimEnd", 0),
    ("String.prototype.normalize", 0),
    ("String.prototype.isWellFormed", 0),
    ("String.prototype.toWellFormed", 0),
    ("String.prototype.toUpperCase", 0),
    ("String.prototype.toLowerCase", 0),
    ("String.prototype.toLocaleUpperCase", 0),
    ("String.prototype.toLocaleLowerCase", 0),
    ("String.prototype.at", 1),
    ("String.prototype.charAt", 1),
    ("String.prototype.charCodeAt", 1),
    ("String.prototype.codePointAt", 1),
    ("String.prototype.concat", 1),
    ("String.prototype.endsWith", 1),
    ("String.prototype.match", 1),
    ("String.prototype.matchAll", 1),
    ("RegExpStringIterator.prototype.next", 0),
    ("String.prototype.search", 1),
    ("String.prototype.includes", 1),
    ("String.prototype.indexOf", 1),
    ("String.prototype.lastIndexOf", 1),
    ("String.prototype.padEnd", 1),
    ("String.prototype.padStart", 1),
    ("String.prototype.repeat", 1),
    ("String.prototype.startsWith", 1),
    ("String.prototype.slice", 2),
    ("String.prototype.substring", 2),
    ("String.prototype.substr", 2),
    ("String.prototype.split", 2),
    ("String.prototype.replace", 2),
    ("String.prototype.replaceAll", 2),
    ("Boolean.prototype.valueOf", 0),
    ("Boolean.prototype.toString", 0),
    ("Number.prototype.valueOf", 0),
    ("Number.prototype.toString", 1),
    ("Number.prototype.toFixed", 1),
    ("Number.prototype.toPrecision", 1),
    ("Number.prototype.toExponential", 1),
    ("Number.isNaN", 1),
    ("Number.isFinite", 1),
    ("Number.isInteger", 1),
    ("Number.isSafeInteger", 1),
    ("BigInt.asUintN", 2),
    ("BigInt.asIntN", 2),
    ("BigInt.prototype.valueOf", 0),
    ("BigInt.prototype.toString", 0),
    ("ArrayBuffer.prototype.byteLength", 0),
    ("ArrayBuffer.prototype.maxByteLength", 0),
    ("ArrayBuffer.prototype.resizable", 0),
    ("ArrayBuffer.prototype.detached", 0),
    ("ArrayBuffer.prototype.immutable", 0),
    ("ArrayBuffer.prototype.transferToImmutable", 0),
    ("ArrayBuffer.prototype.sliceToImmutable", 2),
    ("SharedArrayBuffer.prototype.byteLength", 0),
    ("SharedArrayBuffer.prototype.maxByteLength", 0),
    ("SharedArrayBuffer.prototype.growable", 0),
    ("TypedArray.prototype.buffer", 0),
    ("TypedArray.prototype.length", 0),
    ("TypedArray.prototype.byteOffset", 0),
    ("TypedArray.prototype.byteLength", 0),
    ("DataView.prototype.buffer", 0),
    ("DataView.prototype.byteOffset", 0),
    ("DataView.prototype.byteLength", 0),
    ("ArrayBuffer.isView", 1),
    ("ArrayBuffer.prototype.resize", 1),
    ("ArrayBuffer.prototype.transfer", 0),
    ("ArrayBuffer.prototype.transferToFixedLength", 0),
    ("ArrayBuffer.prototype.slice", 2),
    ("SharedArrayBuffer.prototype.grow", 1),
    ("SharedArrayBuffer.prototype.slice", 2),
    ("Uint8Array.fromHex", 1),
    ("Uint8Array.fromBase64", 1),
    ("Uint8Array.prototype.toHex", 0),
    ("Uint8Array.prototype.toBase64", 0),
    ("Uint8Array.prototype.setFromHex", 1),
    ("Uint8Array.prototype.setFromBase64", 1),
    ("TypedArray.from", 1),
    ("TypedArray.of", 0),
    ("TypedArray.prototype.every", 1),
    ("TypedArray.prototype.find", 1),
    ("TypedArray.prototype.findIndex", 1),
    ("TypedArray.prototype.findLast", 1),
    ("TypedArray.prototype.findLastIndex", 1),
    ("TypedArray.prototype.forEach", 1),
    ("TypedArray.prototype.includes", 1),
    ("TypedArray.prototype.indexOf", 1),
    ("TypedArray.prototype.join", 1),
    ("TypedArray.prototype.lastIndexOf", 1),
    ("TypedArray.prototype.reduce", 1),
    ("TypedArray.prototype.reduceRight", 1),
    ("TypedArray.prototype.some", 1),
    ("TypedArray.prototype.toLocaleString", 0),
    ("TypedArray.prototype.toReversed", 0),
    ("TypedArray.prototype.toSorted", 1),
    ("TypedArray.prototype.with", 2),
    ("TypedArray.prototype.map", 1),
    ("TypedArray.prototype.filter", 1),
    ("TypedArray.prototype.sort", 1),
    ("TypedArray.prototype.reverse", 0),
    ("TypedArray.prototype.copyWithin", 2),
    ("TypedArray.prototype.set", 1),
    ("TypedArray.prototype.fill", 1),
    ("TypedArray.prototype.subarray", 2),
    ("TypedArray.prototype.slice", 2),
    ("TypedArray.prototype.at", 1),
    ("DataView.prototype.getInt8", 1),
    ("DataView.prototype.setInt8", 2),
    ("DataView.prototype.getUint8", 1),
    ("DataView.prototype.setUint8", 2),
    ("DataView.prototype.getInt16", 1),
    ("DataView.prototype.setInt16", 2),
    ("DataView.prototype.getUint16", 1),
    ("DataView.prototype.setUint16", 2),
    ("DataView.prototype.getInt32", 1),
    ("DataView.prototype.setInt32", 2),
    ("DataView.prototype.getUint32", 1),
    ("DataView.prototype.setUint32", 2),
    ("DataView.prototype.getFloat16", 1),
    ("DataView.prototype.setFloat16", 2),
    ("DataView.prototype.getFloat32", 1),
    ("DataView.prototype.setFloat32", 2),
    ("DataView.prototype.getFloat64", 1),
    ("DataView.prototype.setFloat64", 2),
    ("DataView.prototype.getBigInt64", 1),
    ("DataView.prototype.setBigInt64", 2),
    ("DataView.prototype.getBigUint64", 1),
    ("DataView.prototype.setBigUint64", 2),
    ("Object.create", 2),
    ("Object.getOwnPropertySymbols", 1),
    ("Symbol.for", 1),
    ("Symbol.keyFor", 1),
    ("Symbol.prototype.description", 0),
    ("Symbol.prototype.valueOf", 0),
    ("Symbol.prototype.toString", 0),
    ("Object.groupBy", 2),
    ("Map.groupBy", 2),
    ("Promise.all", 1),
    ("Promise.allSettled", 1),
    ("Promise.any", 1),
    ("Promise.race", 1),
    ("Promise.allKeyed", 1),
    ("Promise.allSettledKeyed", 1),
    ("Promise.resolve", 1),
    ("Promise.reject", 1),
    ("Promise.try", 1),
    ("Promise.withResolvers", 0),
    ("Promise.prototype.then", 2),
    ("Promise.prototype.catch", 1),
    ("Promise.prototype.finally", 1),
    ("Map.prototype.getOrInsert", 2),
    ("Map.prototype.getOrInsertComputed", 2),
    ("WeakMap.prototype.getOrInsert", 2),
    ("WeakMap.prototype.getOrInsertComputed", 2),
    ("Set.prototype.union", 1),
    ("Set.prototype.difference", 1),
    ("Set.prototype.intersection", 1),
    ("Set.prototype.symmetricDifference", 1),
    ("Set.prototype.isDisjointFrom", 1),
    ("Set.prototype.isSubsetOf", 1),
    ("Set.prototype.isSupersetOf", 1),
    ("AsyncFromSyncIterator.prototype.next", 1),
    ("AsyncFromSyncIterator.prototype.return", 1),
    ("AsyncFromSyncIterator.prototype.throw", 1),
    ("AsyncGenerator.prototype.next", 1),
    ("AsyncGenerator.prototype.return", 1),
    ("AsyncGenerator.prototype.throw", 1),
    ("Generator.prototype.next", 1),
    ("Generator.prototype.return", 1),
    ("Generator.prototype.throw", 1),
    ("Map.prototype.get", 1),
    ("Map.prototype.set", 2),
    ("Map.prototype.has", 1),
    ("Map.prototype.delete", 1),
    ("Map.prototype.clear", 0),
    ("Map.prototype.forEach", 1),
    ("Map.prototype.keys", 0),
    ("Map.prototype.entries", 0),
    ("Map.prototype.values", 0),
    ("Map.prototype.size", 0),
    ("Set.prototype.has", 1),
    ("Set.prototype.add", 1),
    ("Set.prototype.delete", 1),
    ("Set.prototype.clear", 0),
    ("Set.prototype.forEach", 1),
    ("Set.prototype.keys", 0),
    ("Set.prototype.entries", 0),
    ("Set.prototype.values", 0),
    ("Set.prototype.size", 0),
    ("WeakMap.prototype.get", 1),
    ("WeakMap.prototype.set", 2),
    ("WeakMap.prototype.has", 1),
    ("WeakMap.prototype.delete", 1),
    ("WeakSet.prototype.has", 1),
    ("WeakSet.prototype.add", 1),
    ("WeakSet.prototype.delete", 1),
    ("WeakRef.prototype.deref", 0),
    ("FinalizationRegistry.prototype.register", 2),
    ("FinalizationRegistry.prototype.unregister", 1),
    ("ArrayIterator.prototype.next", 0),
    ("MapIterator.prototype.next", 0),
    ("SetIterator.prototype.next", 0),
    ("StringIterator.prototype.next", 0),
    ("ShadowRealm.prototype.evaluate", 1),
    ("ShadowRealm.prototype.importValue", 2),
    ("AsyncDisposableStack.prototype.adopt", 2),
    ("AsyncDisposableStack.prototype.defer", 1),
    ("AsyncDisposableStack.prototype.disposeAsync", 0),
    ("AsyncDisposableStack.prototype.disposed", 0),
    ("AsyncDisposableStack.prototype.move", 0),
    ("AsyncDisposableStack.prototype.use", 1),
    ("DisposableStack.prototype.adopt", 2),
    ("DisposableStack.prototype.defer", 1),
    ("DisposableStack.prototype.dispose", 0),
    ("DisposableStack.prototype.disposed", 0),
    ("DisposableStack.prototype.move", 0),
    ("DisposableStack.prototype.use", 1),
    ("Iterator.prototype.identity", 0),
    ("Iterator.prototype.map", 1),
    ("Iterator.prototype.filter", 1),
    ("Iterator.prototype.flatMap", 1),
    ("Iterator.prototype.take", 1),
    ("Iterator.prototype.drop", 1),
    ("Iterator.prototype.windows", 1),
    ("Iterator.prototype.chunks", 1),
    ("Iterator.concat", 0),
    ("Iterator.zip", 1),
    ("Iterator.zipKeyed", 1),
    ("IteratorHelper.prototype.next", 0),
    ("IteratorHelper.prototype.return", 0),
    ("Iterator.from", 1),
    ("WrappedIterator.prototype.next", 0),
    ("WrappedIterator.prototype.return", 0),
    ("Iterator.prototype.toArray", 0),
    ("Iterator.prototype.join", 1),
    ("Iterator.prototype.includes", 1),
    ("Iterator.prototype.every", 1),
    ("Iterator.prototype.some", 1),
    ("Iterator.prototype.find", 1),
    ("Iterator.prototype.forEach", 1),
    ("Iterator.prototype.reduce", 1),
    ("Array.prototype.keys", 0),
    ("Array.prototype.entries", 0),
    ("Array.prototype.values", 0),
    ("TypedArray.prototype.keys", 0),
    ("TypedArray.prototype.entries", 0),
    ("TypedArray.prototype.values", 0),
    ("Object.keys", 1),
    ("Object.entries", 1),
    ("Object.fromEntries", 1),
    ("Object.values", 1),
    ("Object.defineProperty", 3),
    ("Object.defineProperties", 2),
    ("Object.is", 2),
    ("Object.getOwnPropertyDescriptor", 2),
    ("Object.getOwnPropertyDescriptors", 1),
    ("Object.getOwnPropertyNames", 1),
    ("Object.hasOwn", 2),
    ("Object.assign", 2),
    ("Object.getPrototypeOf", 1),
    ("Object.setPrototypeOf", 2),
    ("Object.preventExtensions", 1),
    ("Object.isExtensible", 1),
    ("Object.freeze", 1),
    ("Object.isFrozen", 1),
    ("Object.seal", 1),
    ("Object.isSealed", 1),
    ("Object.prototype.__defineGetter__", 2),
    ("Object.prototype.__defineSetter__", 2),
    ("Object.prototype.__lookupGetter__", 1),
    ("Object.prototype.__lookupSetter__", 1),
    ("Object.prototype.hasOwnProperty", 1),
    ("Object.prototype.propertyIsEnumerable", 1),
    ("Object.prototype.isPrototypeOf", 1),
    ("Object.prototype.toString", 0),
    ("Object.prototype.toLocaleString", 0),
    ("Object.prototype.valueOf", 0),
    ("Function.prototype.toString", 0),
    ("Function.prototype.call", 1),
    ("Function.prototype.bind", 1),
    ("Function.prototype.apply", 2),
    ("Reflect.ownKeys", 1),
    ("Reflect.get", 2),
    ("Reflect.set", 3),
    ("Reflect.has", 2),
    ("Reflect.defineProperty", 3),
    ("Reflect.getOwnPropertyDescriptor", 2),
    ("Reflect.deleteProperty", 2),
    ("Reflect.getPrototypeOf", 1),
    ("Reflect.setPrototypeOf", 2),
    ("Reflect.isExtensible", 1),
    ("Reflect.preventExtensions", 1),
    ("Reflect.apply", 3),
    ("Reflect.construct", 2),
    ("Error.prototype.toString", 0),
    ("Error.isError", 1),
    ("Proxy.revocable", 2),
    ("Array.isArray", 1),
    ("Array.of", 0),
    ("Array.prototype.at", 1),
    ("Array.prototype.every", 1),
    ("Array.prototype.fill", 1),
    ("Array.prototype.filter", 1),
    ("Array.prototype.find", 1),
    ("Array.prototype.findIndex", 1),
    ("Array.prototype.findLast", 1),
    ("Array.prototype.findLastIndex", 1),
    ("Array.prototype.flat", 0),
    ("Array.prototype.flatMap", 1),
    ("Array.prototype.forEach", 1),
    ("Array.prototype.includes", 1),
    ("Array.prototype.indexOf", 1),
    ("Array.prototype.join", 1),
    ("Array.prototype.lastIndexOf", 1),
    ("Array.prototype.map", 1),
    ("Array.prototype.pop", 0),
    ("Array.prototype.push", 1),
    ("Array.prototype.reduce", 1),
    ("Array.prototype.reduceRight", 1),
    ("Array.prototype.reverse", 0),
    ("Array.prototype.shift", 0),
    ("Array.prototype.concat", 1),
    ("Array.prototype.copyWithin", 2),
    ("Array.prototype.with", 2),
    ("Array.prototype.sort", 1),
    ("Array.prototype.toSorted", 1),
    ("Array.prototype.slice", 2),
    ("Array.prototype.splice", 2),
    ("Array.prototype.toSpliced", 2),
    ("Array.prototype.some", 1),
    ("Array.prototype.toReversed", 0),
    ("Array.prototype.toLocaleString", 0),
    ("Array.prototype.toString", 0),
    ("Array.prototype.unshift", 1),
    ("Array.from", 1),
    ("Array.fromAsync", 1),
];

pub(super) fn arg(args: &[V], index: usize) -> V {
    args.get(index).cloned().unwrap_or(V::Undefined)
}
impl Runtime {
    pub(super) fn intrinsic(&self, id: &str) -> Js<Key> {
        self.intrinsics.get(id).copied().ok_or(Fault::Internal)
    }
    fn install_cell(&mut self, id: &'static str, object: JsObject) -> Js<Key> {
        let k = self
            .heap
            .intrinsic(Cell::Object(object))
            .ok_or(Fault::Limit("intrinsics"))?;
        self.intrinsics.insert(id, k);
        Ok(k)
    }
    fn install_global(&mut self, id: &'static str, key: Key) -> Js<()> {
        self.object_mut(self.global)?
            .insert(id.into(), Property::hidden(V::Object(key)));
        Ok(())
    }
    fn install_function_properties(
        obj: &mut JsObject,
        name: &str,
        length: usize,
        configurable: bool,
    ) {
        for (key, value) in [
            ("length", V::Number(length as f64)),
            ("name", V::text(name)),
        ] {
            obj.insert(
                key.into(),
                Property {
                    configurable,
                    ..Property::fixed(value)
                },
            );
        }
    }
    pub(super) fn install_function(
        &mut self,
        id: &'static str,
        name: &str,
        length: usize,
    ) -> Js<Key> {
        let proto = self.intrinsic("Function.prototype")?;
        let mut obj = JsObject::new(Some(proto), ObjectKind::Builtin(id, name.into()));
        Self::install_function_properties(&mut obj, name, length, id != "%ThrowTypeError%");
        obj.extensible = id != "%ThrowTypeError%";
        self.install_cell(id, obj)
    }
    pub(super) fn install(&mut self) -> Js<()> {
        let root = self.install_cell(
            "Object.prototype",
            JsObject::new(None, ObjectKind::Ordinary),
        )?;
        self.object_mut(self.global)?.proto = Some(root);
        let mut function = JsObject::new(
            Some(root),
            ObjectKind::Builtin("Function.prototype", "".into()),
        );
        Self::install_function_properties(&mut function, "", 0, true);
        self.install_cell("Function.prototype", function)?;
        let get = self.install_function("get __proto__", "get __proto__", 0)?;
        let set = self.install_function("set __proto__", "set __proto__", 1)?;
        self.object_mut(root)?.insert(
            "__proto__".into(),
            Property {
                enumerable: false,
                ..Property::accessor(V::Object(get), V::Object(set))
            },
        );
        let typed = self.install_cell(
            "TypedArray.prototype",
            JsObject::new(Some(root), ObjectKind::Ordinary),
        )?;
        let typed_ctor = self.install_function("TypedArray", "TypedArray", 0)?;
        self.object_mut(typed_ctor)?
            .insert("prototype".into(), Property::fixed(V::Object(typed)));
        self.object_mut(typed)?.insert(
            "constructor".into(),
            Property::hidden(V::Object(typed_ctor)),
        );
        for &(name, prototype, length) in CONSTRUCTORS {
            let proto = if let Some(k) = self.intrinsics.get(prototype) {
                *k
            } else {
                let kind = match name {
                    "Array" => ObjectKind::Array,
                    "String" => ObjectKind::Boxed(V::text("")),
                    "Number" => ObjectKind::Boxed(V::Number(0.)),
                    "Boolean" => ObjectKind::Boxed(V::Bool(false)),
                    _ => ObjectKind::Ordinary,
                };
                self.install_cell(prototype, JsObject::new(Some(root), kind))?
            };
            let k = self.install_function(name, name.rsplit('.').next().unwrap_or(name), length)?;
            self.object_mut(k)?
                .insert("prototype".into(), Property::fixed(V::Object(proto)));
            self.object_mut(proto)?
                .insert("constructor".into(), Property::hidden(V::Object(k)));
            if name.ends_with("Error") {
                if name != "Error" {
                    let parent = self.intrinsic("Error")?;
                    let parent_proto = self.intrinsic("Error.prototype")?;
                    self.object_mut(k)?.proto = Some(parent);
                    self.object_mut(proto)?.proto = Some(parent_proto);
                }
                self.object_mut(proto)?
                    .insert("name".into(), Property::hidden(V::text(name)));
                self.object_mut(proto)?
                    .insert("message".into(), Property::hidden(V::text("")));
            }
            if let Some(e) = views::element(name) {
                self.object_mut(k)?.proto = Some(typed_ctor);
                self.object_mut(proto)?.proto = Some(typed);
                for owner in [proto, k] {
                    self.object_mut(owner)?.insert(
                        "BYTES_PER_ELEMENT".into(),
                        Property::fixed(V::Number(e.width() as f64)),
                    );
                }
            }
            if !name.contains('.') {
                self.install_global(name, k)?;
            }
        }
        let number = self.intrinsic("Number")?;
        for (name, value) in [
            ("EPSILON", f64::EPSILON),
            ("MAX_VALUE", f64::MAX),
            ("MIN_VALUE", f64::from_bits(1)),
            ("MAX_SAFE_INTEGER", 9007199254740991.),
            ("MIN_SAFE_INTEGER", -9007199254740991.),
            ("POSITIVE_INFINITY", f64::INFINITY),
            ("NEGATIVE_INFINITY", f64::NEG_INFINITY),
            ("NaN", f64::NAN),
        ] {
            self.object_mut(number)?
                .insert(name.into(), Property::fixed(V::Number(value)));
        }
        let proxy = self.install_function("Proxy", "Proxy", 2)?;
        self.install_global("Proxy", proxy)?;
        for (name, length) in [("parseInt", 2), ("parseFloat", 1)] {
            let k = self.install_function(name, name, length)?;
            self.install_global(name, k)?;
            self.object_mut(number)?
                .insert(name.into(), Property::hidden(V::Object(k)));
        }
        for name in [
            "eval",
            "isFinite",
            "isNaN",
            "encodeURI",
            "encodeURIComponent",
            "decodeURI",
            "decodeURIComponent",
        ] {
            let k = self.install_function(name, name, 1)?;
            self.install_global(name, k)?;
        }
        for &name in NAMESPACES {
            let k = self.install_cell(name, JsObject::new(Some(root), ObjectKind::Ordinary))?;
            self.install_global(name, k)?;
        }
        let now = self.install_cell(
            "Temporal.Now",
            JsObject::new(Some(root), ObjectKind::Ordinary),
        )?;
        let temporal = self.intrinsic("Temporal")?;
        self.object_mut(temporal)?
            .insert("Now".into(), Property::hidden(V::Object(now)));
        self.install_cell(
            "Segments.prototype",
            JsObject::new(Some(root), ObjectKind::Ordinary),
        )?;
        self.install_symbols()?;
        let mut exclusions = JsObject::new(None, ObjectKind::Ordinary);
        for name in [
            "at",
            "copyWithin",
            "entries",
            "fill",
            "find",
            "findIndex",
            "findLast",
            "findLastIndex",
            "flat",
            "flatMap",
            "includes",
            "keys",
            "toReversed",
            "toSorted",
            "toSpliced",
            "values",
        ] {
            exclusions.insert(name.into(), Property::data(V::Bool(true)));
        }
        let list = self.install_cell("Array.unscopables", exclusions)?;
        let tag = self.symbols.well_known("unscopables")?;
        let field: Rc<str> = tag.symbol_name().into();
        let array = self.intrinsic("Array.prototype")?;
        let target = self.object_mut(array)?;
        target.symbols.insert(field.clone(), tag);
        target.insert(
            field,
            Property {
                configurable: true,
                ..Property::fixed(V::Object(list))
            },
        );
        let iterator = self.intrinsic("Iterator.prototype")?;
        self.install_cell(
            "WrappedIterator.prototype",
            JsObject::new(Some(iterator), ObjectKind::Ordinary),
        )?;
        for (name, get, set) in [
            (
                "constructor",
                "Iterator.getConstructor",
                "Iterator.setConstructor",
            ),
            ("[Symbol.toStringTag]", "Iterator.getTag", "Iterator.setTag"),
        ] {
            let getter = self.install_function(get, &format!("get {name}"), 0)?;
            let setter = self.install_function(set, &format!("set {name}"), 1)?;
            let field = if name == "constructor" {
                Rc::from(name)
            } else {
                let tag = self.symbols.well_known("toStringTag")?;
                let field: Rc<str> = tag.symbol_name().into();
                self.object_mut(iterator)?
                    .symbols
                    .insert(field.clone(), tag);
                field
            };
            self.object_mut(iterator)?.insert(
                field,
                Property {
                    enumerable: false,
                    ..Property::accessor(V::Object(getter), V::Object(setter))
                },
            );
        }
        let async_iterator = self.install_cell(
            "AsyncIterator.prototype",
            JsObject::new(Some(root), ObjectKind::Ordinary),
        )?;
        let identity = self.install_function(
            "AsyncIterator.prototype.identity",
            "[Symbol.asyncIterator]",
            0,
        )?;
        let symbol = self.symbols.well_known("asyncIterator")?;
        let field: Rc<str> = symbol.symbol_name().into();
        let target = self.object_mut(async_iterator)?;
        target.symbols.insert(field.clone(), symbol);
        target.insert(field, Property::hidden(V::Object(identity)));
        let dispose = self.install_function(
            "AsyncIterator.prototype.dispose",
            "[Symbol.asyncDispose]",
            0,
        )?;
        let symbol = self.symbols.well_known("asyncDispose")?;
        let field: Rc<str> = symbol.symbol_name().into();
        let target = self.object_mut(async_iterator)?;
        target.symbols.insert(field.clone(), symbol);
        target.insert(field, Property::hidden(V::Object(dispose)));
        self.install_cell(
            "AsyncFromSyncIterator.prototype",
            JsObject::new(Some(async_iterator), ObjectKind::Ordinary),
        )?;
        for (id, label) in [
            ("AsyncGenerator.prototype", "AsyncGenerator"),
            ("RegExpStringIterator.prototype", "RegExp String Iterator"),
            ("SegmentIterator.prototype", "Segmenter String Iterator"),
            ("StringIterator.prototype", "String Iterator"),
            ("IteratorHelper.prototype", "Iterator Helper"),
            ("ArrayIterator.prototype", "Array Iterator"),
            ("Generator.prototype", "Generator"),
            ("MapIterator.prototype", "Map Iterator"),
            ("SetIterator.prototype", "Set Iterator"),
        ] {
            let parent = if id == "AsyncGenerator.prototype" {
                async_iterator
            } else {
                iterator
            };
            let mut proto = JsObject::new(Some(parent), ObjectKind::Ordinary);
            let tag = self.symbols.well_known("toStringTag")?;
            let field: Rc<str> = tag.symbol_name().into();
            proto.symbols.insert(field.clone(), tag);
            proto.insert(
                field,
                Property {
                    configurable: true,
                    ..Property::fixed(V::text(label))
                },
            );
            self.install_cell(id, proto)?;
        }
        let function = self.intrinsic("Function.prototype")?;
        for (name, prototype_name) in [
            ("GeneratorFunction", "GeneratorFunction.prototype"),
            ("AsyncFunction", "AsyncFunction.prototype"),
            ("AsyncGeneratorFunction", "AsyncGeneratorFunction.prototype"),
        ] {
            let prototype = self.install_cell(
                prototype_name,
                JsObject::new(Some(function), ObjectKind::Ordinary),
            )?;
            let ctor = self.install_function(name, name, 1)?;
            self.object_mut(ctor)?.proto = Some(self.intrinsic("Function")?);
            self.object_mut(ctor)?
                .insert("prototype".into(), Property::fixed(V::Object(prototype)));
            let link = |key| Property {
                configurable: true,
                ..Property::fixed(V::Object(key))
            };
            self.object_mut(prototype)?
                .insert("constructor".into(), link(ctor));
            if matches!(name, "GeneratorFunction" | "AsyncGeneratorFunction") {
                let generator = self.intrinsic(if name == "GeneratorFunction" {
                    "Generator.prototype"
                } else {
                    "AsyncGenerator.prototype"
                })?;
                self.object_mut(prototype)?
                    .insert("prototype".into(), link(generator));
                self.object_mut(generator)?
                    .insert("constructor".into(), link(prototype));
            }
            let tag = self.symbols.well_known("toStringTag")?;
            let key: Rc<str> = tag.symbol_name().into();
            self.object_mut(prototype)?.symbols.insert(key.clone(), tag);
            self.object_mut(prototype)?.insert(
                key,
                Property {
                    configurable: true,
                    ..Property::fixed(V::text(name))
                },
            );
        }
        self.install_math()?;
        for &(id, _, _) in CONSTRUCTORS {
            if let Some((namespace, name)) = id.split_once('.') {
                let constructor = self.intrinsic(id)?;
                let owner = self.intrinsic(namespace)?;
                self.object_mut(owner)?
                    .insert(name.into(), Property::hidden(V::Object(constructor)));
            }
        }
        for name in [
            "JSON",
            "Atomics",
            "Intl",
            "Temporal",
            "Temporal.Now",
            "Temporal.Duration.prototype",
            "Temporal.PlainTime.prototype",
            "Temporal.PlainMonthDay.prototype",
            "Temporal.PlainYearMonth.prototype",
            "Temporal.PlainDate.prototype",
            "Temporal.PlainDateTime.prototype",
            "Temporal.ZonedDateTime.prototype",
            "Temporal.Instant.prototype",
            "ShadowRealm.prototype",
            "DisposableStack.prototype",
            "AsyncDisposableStack.prototype",
            "ArrayBuffer.prototype",
            "SharedArrayBuffer.prototype",
            "DataView.prototype",
            "Reflect",
            "Promise.prototype",
            "Map.prototype",
            "Set.prototype",
            "WeakMap.prototype",
            "WeakSet.prototype",
            "WeakRef.prototype",
            "FinalizationRegistry.prototype",
            "BigInt.prototype",
            "Symbol.prototype",
        ]
        .into_iter()
        .chain(
            CONSTRUCTORS
                .iter()
                .filter(|c| c.0.starts_with("Intl."))
                .map(|c| c.1),
        ) {
            let namespace = self.intrinsic(name)?;
            let key = self.symbols.well_known("toStringTag")?;
            let field: Rc<str> = key.symbol_name().into();
            let obj = self.object_mut(namespace)?;
            obj.symbols.insert(field.clone(), key);
            obj.insert(
                field,
                Property {
                    configurable: true,
                    ..Property::fixed(V::text(name.strip_suffix(".prototype").unwrap_or(name)))
                },
            );
        }
        let error = self.intrinsic("Error.prototype")?;
        let get = self.install_function("Error.getStack", "get stack", 0)?;
        let set = self.install_function("Error.setStack", "set stack", 1)?;
        self.object_mut(error)?.insert(
            "stack".into(),
            Property {
                enumerable: false,
                ..Property::accessor(V::Object(get), V::Object(set))
            },
        );
        for (prototype, method) in [
            ("Date.prototype", "Date.primitive"),
            ("Symbol.prototype", "Symbol.primitive"),
        ] {
            let proto = self.intrinsic(prototype)?;
            let symbol = self.symbols.well_known("toPrimitive")?;
            let func = self.install_function(method, "[Symbol.toPrimitive]", 1)?;
            let target = self.object_mut(proto)?;
            let field: Rc<str> = symbol.symbol_name().into();
            target.symbols.insert(field.clone(), symbol);
            target.insert(
                field,
                Property {
                    writable: false,
                    ..Property::hidden(V::Object(func))
                },
            );
        }
        for &(id, length) in METHODS {
            if !self.await_dictionary
                && matches!(id, "Promise.allKeyed" | "Promise.allSettledKeyed")
            {
                continue;
            }
            let (base, name) = id.rsplit_once('.').ok_or(Fault::Internal)?;
            let target = self.intrinsic(base)?;
            let getter = (base.starts_with("Temporal.")
                && base.ends_with(".prototype")
                && matches!(
                    name,
                    "year"
                        | "month"
                        | "day"
                        | "hour"
                        | "minute"
                        | "second"
                        | "millisecond"
                        | "microsecond"
                        | "nanosecond"
                        | "years"
                        | "months"
                        | "weeks"
                        | "days"
                        | "hours"
                        | "minutes"
                        | "seconds"
                        | "milliseconds"
                        | "microseconds"
                        | "nanoseconds"
                        | "calendarId"
                        | "monthCode"
                        | "era"
                        | "eraYear"
                        | "dayOfWeek"
                        | "dayOfYear"
                        | "weekOfYear"
                        | "yearOfWeek"
                        | "daysInWeek"
                        | "daysInMonth"
                        | "daysInYear"
                        | "monthsInYear"
                        | "inLeapYear"
                        | "hoursInDay"
                        | "timeZoneId"
                        | "offset"
                        | "offsetNanoseconds"
                        | "sign"
                        | "blank"
                        | "epochMilliseconds"
                        | "epochNanoseconds"
                ))
                || matches!(name, "size" | "description" | "disposed")
                || id == "Intl.Collator.prototype.compare"
                || id == "Intl.DateTimeFormat.prototype.format"
                || id == "Intl.NumberFormat.prototype.format"
                || views::is_getter(name)
                || base == "RegExp.prototype" && regexp::getter(name)
                || base == "Intl.Locale.prototype"
                    && !name.starts_with("get")
                    && !matches!(name, "maximize" | "minimize" | "toString");
            let display = if id == "Iterator.prototype.identity" {
                "[Symbol.iterator]".to_owned()
            } else if getter {
                format!("get {name}")
            } else {
                name.to_owned()
            };
            let func = self.install_function(id, &display, length)?;
            let desc = if getter {
                Property {
                    enumerable: false,
                    ..Property::accessor(V::Object(func), V::Undefined)
                }
            } else {
                Property::hidden(V::Object(func))
            };
            if id != "Iterator.prototype.identity" {
                self.object_mut(target)?.insert(name.into(), desc);
            }
        }
        let to_string = self.intrinsic("Array.prototype.toString")?;
        self.object_mut(typed)?
            .insert("toString".into(), Property::hidden(V::Object(to_string)));
        let symbol = self.symbols.well_known("asyncDispose")?;
        let field: Rc<str> = symbol.symbol_name().into();
        let method = self.intrinsic("AsyncDisposableStack.prototype.disposeAsync")?;
        let proto = self.intrinsic("AsyncDisposableStack.prototype")?;
        let target = self.object_mut(proto)?;
        target.symbols.insert(field.clone(), symbol);
        target.insert(field, Property::hidden(V::Object(method)));
        let iter_dispose =
            self.install_function("Iterator.prototype.dispose", "[Symbol.dispose]", 0)?;
        let symbol = self.symbols.well_known("dispose")?;
        for (proto, method) in [
            (iterator, iter_dispose),
            (
                self.intrinsic("DisposableStack.prototype")?,
                self.intrinsic("DisposableStack.prototype.dispose")?,
            ),
        ] {
            let field: Rc<str> = symbol.symbol_name().into();
            let target = self.object_mut(proto)?;
            target.symbols.insert(field.clone(), symbol);
            target.insert(field, Property::hidden(V::Object(method)));
        }

        let species = self.symbols.well_known("species")?;
        for (class, id) in [
            ("Array", "Array.species"),
            ("Promise", "Promise.species"),
            ("Map", "Map.species"),
            ("Set", "Set.species"),
            ("RegExp", "RegExp.species"),
            ("ArrayBuffer", "ArrayBuffer.species"),
            ("TypedArray", "TypedArray.species"),
            ("SharedArrayBuffer", "SharedArrayBuffer.species"),
        ] {
            let getter = self.install_function(id, "get [Symbol.species]", 0)?;
            let ctor = self.intrinsic(class)?;
            let target = self.object_mut(ctor)?;
            let field: Rc<str> = species.symbol_name().into();
            target.symbols.insert(field.clone(), species);
            target.insert(
                field,
                Property {
                    enumerable: false,
                    ..Property::accessor(V::Object(getter), V::Undefined)
                },
            );
        }
        for (name, id, arity) in [
            ("match", "RegExp.prototype.match", 1),
            ("matchAll", "RegExp.prototype.matchAll", 1),
            ("search", "RegExp.prototype.search", 1),
            ("replace", "RegExp.prototype.replace", 2),
            ("split", "RegExp.prototype.split", 2),
        ] {
            let func = self.install_function(id, &format!("[Symbol.{name}]"), arity)?;
            let symbol = self.symbols.well_known(name)?;
            let proto = self.intrinsic("RegExp.prototype")?;
            let target = self.object_mut(proto)?;
            let field: Rc<str> = symbol.symbol_name().into();
            target.symbols.insert(field.clone(), symbol);
            target.insert(field, Property::hidden(V::Object(func)));
        }
        let throw = V::Object(self.install_function("%ThrowTypeError%", "", 0)?);
        self.install_function("Function.legacyCaller", "get caller", 0)?;
        let functions = self.intrinsic("Function.prototype")?;
        let method = self.install_function("Function.hasInstance", "[Symbol.hasInstance]", 1)?;
        let symbol = self.symbols.well_known("hasInstance")?;
        let field: Rc<str> = symbol.symbol_name().into();
        self.object_mut(functions)?
            .symbols
            .insert(field.clone(), symbol);
        self.object_mut(functions)?
            .insert(field, Property::fixed(V::Object(method)));
        for name in ["caller", "arguments"] {
            self.object_mut(functions)?.insert(
                name.into(),
                Property {
                    enumerable: false,
                    ..Property::accessor(throw.clone(), throw.clone())
                },
            );
        }
        let tag = self.symbols.well_known("toStringTag")?;
        let getter = self.install_function("TypedArray.tag", "get [Symbol.toStringTag]", 0)?;
        let proto = self.intrinsic("TypedArray.prototype")?;
        let target = self.object_mut(proto)?;
        let field: Rc<str> = tag.symbol_name().into();
        target.symbols.insert(field.clone(), tag);
        target.insert(
            field,
            Property {
                enumerable: false,
                ..Property::accessor(V::Object(getter), V::Undefined)
            },
        );
        self.install_function("Segments.prototype.iterator", "[Symbol.iterator]", 0)?;
        self.install_function("String.prototype.iterator", "[Symbol.iterator]", 0)?;
        let iter = self.symbols.well_known("iterator")?;
        for (class, method) in [
            ("Segments", "iterator"),
            ("String", "iterator"),
            ("Map", "entries"),
            ("Set", "values"),
            ("Array", "values"),
            ("TypedArray", "values"),
            ("Iterator", "identity"),
        ] {
            let proto = self.intrinsic(&format!("{class}.prototype"))?;
            let func = self.intrinsic(&format!("{class}.prototype.{method}"))?;
            let target = self.object_mut(proto)?;
            let name: Rc<str> = iter.symbol_name().into();
            target.symbols.insert(name.clone(), iter);
            target.insert(name, Property::hidden(V::Object(func)));
            if class == "Set" {
                target.insert("keys".into(), Property::hidden(V::Object(func)));
            }
        }
        Ok(())
    }
    pub(super) fn builtin(
        &mut self,
        id: &'static str,
        this: V,
        args: &[V],
        new_target: Option<Key>,
    ) -> Js<V> {
        if id == "%ThrowTypeError%" {
            return Err(Fault::Native(
                NativeError::Type,
                "Restricted arguments property",
            ));
        }
        let construct = new_target.is_some();
        if id == "Proxy" && !construct {
            return Err(Fault::Native(NativeError::Type, "Proxy requires new"));
        }
        if id == "Proxy" || id == "Proxy.revocable" && !construct {
            return self.new_proxy(args, !construct);
        }
        if matches!(
            id,
            "GeneratorFunction" | "AsyncFunction" | "AsyncGeneratorFunction"
        ) {
            return self.dynamic_function(args, new_target, id);
        }
        if construct
            && (matches!(id, "BigInt" | "Symbol")
                || !CONSTRUCTORS.iter().any(|(name, _, _)| *name == id))
        {
            return Err(Fault::Native(NativeError::Type, "Not a constructor"));
        }
        if id == "AsyncIterator.prototype.dispose" {
            return self.async_iterator_dispose(this);
        }
        if let Some(method) = id.strip_prefix("AsyncFromSyncIterator.prototype.") {
            return self.async_from_sync(this, method, args);
        }
        if id == "AsyncIterator.prototype.identity" {
            return Ok(this);
        }
        if id.starts_with("Promise") {
            return self.promise_builtin(id, this, args, new_target);
        }
        if id.starts_with("ShadowRealm") {
            return self.shadow_builtin(id, this, args, new_target);
        }
        #[cfg(any(test, feature = "test262-agents"))]
        if let Some(method) = id.strip_prefix("Agent.") {
            return self.agent_call(method, args);
        }
        if id == "Test262.createRealm" {
            return self.create_test_realm();
        }
        if id == "Test262.evalScript" {
            return self.realm_script(arg(args, 0));
        }
        if id == "Temporal.Duration.prototype.toLocaleString" {
            return self.duration_builtin(id, this, args, new_target);
        }
        if matches!(
            id,
            "Temporal.Instant.prototype.toLocaleString"
                | "Temporal.ZonedDateTime.prototype.toLocaleString"
                | "Temporal.PlainMonthDay.prototype.toLocaleString"
                | "Temporal.PlainYearMonth.prototype.toLocaleString"
                | "Temporal.PlainTime.prototype.toLocaleString"
                | "Temporal.PlainDate.prototype.toLocaleString"
                | "Temporal.PlainDateTime.prototype.toLocaleString"
        ) {
            return self.datetime_builtin(id, this, args, new_target);
        }
        if id.starts_with("Temporal.") || id == "Date.prototype.toTemporalInstant" {
            return self.temporal_builtin(id, this, args, new_target);
        }
        if id.ends_with("Error") || id.starts_with("Error.") {
            return self.error_builtin(id, this, args, new_target);
        }
        if matches!(
            id,
            "Intl.Collator.supportedLocalesOf"
                | "Intl.DateTimeFormat.supportedLocalesOf"
                | "Intl.NumberFormat.supportedLocalesOf"
                | "Intl.PluralRules.supportedLocalesOf"
                | "Intl.Segmenter.supportedLocalesOf"
                | "Intl.DurationFormat.supportedLocalesOf"
                | "Intl.DisplayNames.supportedLocalesOf"
                | "Intl.ListFormat.supportedLocalesOf"
                | "Intl.RelativeTimeFormat.supportedLocalesOf"
        ) {
            return self.supported_locales(args);
        }
        if id.starts_with("Intl.Segmenter")
            || id.starts_with("Segments.")
            || id.starts_with("SegmentIterator.")
        {
            return self.segment_builtin(id, this, args, new_target);
        }
        if id.starts_with("Intl.DurationFormat") {
            return self.duration_builtin(id, this, args, new_target);
        }
        if id.starts_with("Intl.DisplayNames") {
            return self.display_names_builtin(id, this, args, new_target);
        }
        if id.starts_with("Intl.RelativeTimeFormat") {
            return self.relative_builtin(id, this, args, new_target);
        }
        if id.starts_with("Intl.ListFormat") {
            return self.list_builtin(id, this, args, new_target);
        }
        if id.starts_with("Intl.PluralRules") {
            return self.plural_builtin(id, this, args, new_target);
        }
        if id.starts_with("Intl.DateTimeFormat") || id.starts_with("Date.prototype.toLocale") {
            return self.datetime_builtin(id, this, args, new_target);
        }
        if id.starts_with("Intl.NumberFormat")
            || matches!(
                id,
                "Number.prototype.toLocaleString" | "BigInt.prototype.toLocaleString"
            )
        {
            return self.number_format_builtin(id, this, args, new_target);
        }
        if matches!(id.split('.').next(), Some("String" | "Boolean" | "Number")) {
            return self.primitive_builtin(id, this, args, new_target);
        }
        if id.starts_with("Intl.Collator") {
            return self.collator_builtin(id, this, args, new_target);
        }
        if id.starts_with("Intl.Locale") {
            return self.locale_builtin(id, this, args, new_target);
        }
        if id == "Intl.supportedValuesOf" {
            return self.supported_values(arg(args, 0));
        }
        if id == "Intl.getCanonicalLocales" {
            let list = self.canonical_locales(arg(args, 0))?;
            return self.array_of(list.iter().map(|tag| V::text(tag)));
        }
        if let Some(method) = id.strip_prefix("Atomics.") {
            return self.atomics_builtin(method, args);
        }
        if let Some(method) = id.strip_prefix("JSON.") {
            return self.json_builtin(method, args);
        }
        if let Some(method) = id.strip_prefix("Math.") {
            return self.math_builtin(method, args);
        }
        if let Some(method) = id.strip_prefix("AsyncGenerator.prototype.") {
            return self.async_request(this, method, arg(args, 0));
        }
        if let Some(method) = id.strip_prefix("Generator.prototype.") {
            return self.resume_generator(this.key()?, method, arg(args, 0));
        }
        if id == "Object.groupBy" {
            return self.group_by(args, false);
        }
        if id.starts_with("Iterator") || id.starts_with("WrappedIterator.") {
            return self.iterator_builtin(id, this, args, new_target);
        }
        if id == "AsyncDisposableStack.prototype.disposeAsync" {
            return self.dispose_async_stack(this);
        }
        if id.starts_with("DisposableStack") || id.starts_with("AsyncDisposableStack") {
            return self.disposable_builtin(id, this, args, new_target);
        }
        if id.starts_with("Date") {
            return self.date_builtin(id, this, args, new_target);
        }
        if id.starts_with("RegExp") {
            return self.regexp_builtin(id, this, args, new_target);
        }
        if id.starts_with("Symbol") {
            return self.symbol_builtin(id, this, args);
        }
        if matches!(
            id.split('.').next(),
            Some(
                "Map"
                    | "Set"
                    | "WeakMap"
                    | "WeakSet"
                    | "WeakRef"
                    | "FinalizationRegistry"
                    | "MapIterator"
                    | "SetIterator"
                    | "ArrayIterator"
                    | "StringIterator"
            )
        ) || matches!(
            id.split_once(".prototype."),
            Some(("Array" | "TypedArray", "keys" | "values" | "entries"))
        ) {
            return self.collection_builtin(id, this, args, new_target);
        }
        if matches!(
            id.split('.').next(),
            Some("TypedArray" | "ArrayBuffer" | "DataView" | "SharedArrayBuffer")
        ) || views::element(id).is_some()
        {
            return self.buffer_builtin(id, this, args, new_target);
        }
        if id.starts_with("Uint8Array.") {
            return self.codec(id, this, args);
        }
        if id == "Array.fromAsync" {
            return self.array_from_async(this, args);
        }
        if id.starts_with("Array.prototype.") || id == "Array.from" {
            return self.array_builtin(id, this, args);
        }
        if matches!(
            id,
            "encodeURI" | "encodeURIComponent" | "decodeURI" | "decodeURIComponent"
        ) {
            return self.uri_builtin(id, arg(args, 0));
        }
        if matches!(id, "parseInt" | "parseFloat") {
            return self.parse_numeric(id, args);
        }
        if matches!(id, "isFinite" | "isNaN") {
            let n = self.primitive(arg(args, 0), "number")?.number()?;
            return Ok(V::Bool(if id == "isFinite" {
                n.is_finite()
            } else {
                n.is_nan()
            }));
        }
        if id.starts_with("BigInt") {
            let this = match this {
                V::Object(k) => match &self.object(k)?.kind {
                    ObjectKind::Boxed(value) => value.clone(),
                    _ => this,
                },
                _ => this,
            };
            return bigint::builtin(self, id, this, args);
        }
        let first = arg(args, 0);
        match id {
            "eval" => self.evaluate_text(first, None),
            "Function" => self.dynamic_function(args, new_target, id),
            "get __proto__" => {
                let k = self.box_value(this)?;
                Ok(self.prototype(k)?.map_or(V::Null, V::Object))
            }
            "set __proto__" => {
                if this.nullish() {
                    return Err(Fault::Native(
                        NativeError::Type,
                        "Nullish prototype receiver",
                    ));
                }
                let proto = match first {
                    V::Null => None,
                    V::Object(p) => Some(p),
                    _ => return Ok(V::Undefined),
                };
                if let V::Object(k) = this
                    && !self.set_proto(k, proto)?
                {
                    return Err(Fault::Native(NativeError::Type, "Cannot change prototype"));
                }
                Ok(V::Undefined)
            }
            "Function.prototype" => Ok(V::Undefined),
            "Object" if new_target.is_some() && new_target != Some(self.intrinsic("Object")?) => {
                let proto =
                    self.constructor_prototype(new_target.ok_or(Fault::Internal)?, "Object")?;
                Ok(V::Object(self.ordinary(Some(proto))?))
            }
            "Object" if first.nullish() => Ok(V::Object(self.plain()?)),
            "Object" => Ok(V::Object(self.box_value(first)?)),
            "Array" => {
                let proto = self.constructor_prototype(
                    new_target.unwrap_or(self.intrinsic("Array")?),
                    "Array",
                )?;
                let k = self.alloc(Cell::Object(JsObject::new(Some(proto), ObjectKind::Array)))?;
                if matches!(args, [V::Number(_)]) {
                    self.set(k, "length".into(), first)?;
                } else {
                    for (i, v) in args.iter().enumerate() {
                        self.property(k, i.to_string().into(), v.clone())?;
                    }
                }
                Ok(V::Object(k))
            }
            "Array.species" => Ok(this),
            "Array.of" => self.array_of_receiver(this, args),
            "Array.isArray" => Ok(V::Bool(self.is_array(&first)?)),
            "Function.legacyCaller" => self.legacy_caller(this),
            "Function.hasInstance" => self.ordinary_has_instance(&this, &arg(args, 0)),
            "Function.prototype.toString" => self.function_source(this),
            "Function.prototype.bind" => self.bind_function(this, args),
            "Function.prototype.call" => {
                self.invoke(this, first, args.get(1..).unwrap_or_default(), false)
            }
            "Function.prototype.apply" | "Reflect.apply" | "Reflect.construct" => {
                let (callee, receiver, list) = match id {
                    "Reflect.apply" => (first, arg(args, 1), arg(args, 2)),
                    "Reflect.construct" => (first, V::Undefined, arg(args, 1)),
                    _ => (this, first, arg(args, 1)),
                };
                let new_target = if id == "Reflect.construct" {
                    let new = args.get(2).unwrap_or(&callee).key()?;
                    if !self.constructor(callee.key()?) || !self.constructor(new) {
                        return Err(Fault::Native(NativeError::Type, "Not a constructor"));
                    }
                    Some(new)
                } else {
                    if !self.callable(&callee) {
                        return Err(Fault::Native(NativeError::Type, "Not callable"));
                    }
                    None
                };
                let values = if list.nullish() && id == "Function.prototype.apply" {
                    vec![]
                } else {
                    self.list(list.key()?, false)?
                };
                self.invoke_target(callee, receiver, &values, new_target)
            }
            _ if id.starts_with("Object.") || id.starts_with("Reflect.") => {
                self.object_builtin(id, this, args)
            }
            _ => Err(Fault::Unsupported("built-in function")),
        }
    }
    pub(super) fn list(&mut self, k: Key, keys_only: bool) -> Js<Vec<V>> {
        let n = self.array_like_length(k)?;
        if n > self.limits.operands {
            return Err(Fault::Limit("argument list"));
        }
        (0..n)
            .map(|i| {
                let v = self.get(k, &i.to_string())?;
                if keys_only && !matches!(v, V::String(_) | V::Symbol(_)) {
                    return Err(Fault::Native(NativeError::Type, "Invalid property key"));
                }
                v.trace(&mut |key| self.temporary.push(key));
                Ok(v)
            })
            .collect()
    }
}
