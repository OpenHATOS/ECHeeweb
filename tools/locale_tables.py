"""Generate Boacam locale data from local CLDR 49 and IANA tzdata 2026f archives."""

from collections import Counter
import hashlib
import io
import json
import re
from pathlib import Path
import subprocess
import sys
import tarfile
import xml.etree.ElementTree as xml
import zipfile

OUTPUT = Path(__file__).resolve().parents[1] / "crates/echeeweb-js/src/boacam/runtime/intl"
ARCHIVES = {
    "cldr-localenames-full-49.0.0.tgz": "d00bafb534848f142b3645d6046be81a1094fb00e809cd2c519f5e031198ba11",
    "cldr-dates-full-49.0.0.tgz": "3e194fae3317cfceb1548a223f849407d4f97c827015c1280ddd981eca4214a6",
    "cldr-misc-full-49.0.0.tgz": "d0129e972402b1d6b32ab44c82c5a058c3f721bf61bf07b2b652c9444eba8821",
    "cldr-units-full-49.0.0.tgz": "682630b8d892ed5d7aacc072d56b4f7828a6ed919741f4d0bbac2396c39eef07",
    "core.zip": "78403d8d6fb1fed6e208bf9001bf5be00bb5abfd9f8110dae062bf49309d6a89",
    "cldr-core-49.0.0.tgz": "085b1c7d83f00692505c79d575c21eea89534466eb3e70b455688851a45c87bc",
    "tzdata2026f.tar.gz": "01b4a91cec5167ed48c11e8ab78f2048cead78ce94b0cafcad0ae8c5a3044d3d",
    "cldr-numbers-full-49.0.0.tgz": "753da9481ac5c0d0566a23ab89c3945d7e4cb1dae6f6d5a87c0329a8640e7593",
}


def archive(directory, name):
    path = directory / name
    content = path.read_bytes()
    if hashlib.sha256(content).hexdigest() != ARCHIVES[name]:
        raise ValueError(f"Unexpected SHA-256 for {path}")
    if name.endswith(".zip"):
        return zipfile.ZipFile(io.BytesIO(content))
    return tarfile.open(fileobj=io.BytesIO(content), mode="r:gz")


def collations(core):
    # Convert LDML names to Unicode locale extension values.
    bcp47 = xml.fromstring(core.read("common/bcp47/collation.xml"))
    names = {}
    for item in bcp47.findall("./keyword/key[@name='co']/type"):
        key = item.attrib["name"]
        if key in ("standard", "search") or item.get("deprecated") == "true":
            continue
        names[key] = key
        for alias in item.get("alias", "").split():
            names[alias] = key

    entries = {}
    for path in core.namelist():
        if not path.startswith("common/collation/") or not path.endswith(".xml"):
            continue
        tag = Path(path).stem.replace("_", "-")
        entries[tag] = set()
        for item in xml.fromstring(core.read(path)).findall("./collations/collation"):
            if item.get("alt") or item.get("draft") in ("unconfirmed", "provisional"):
                continue
            kind = item.attrib["type"]
            if kind in names:
                entries[tag].add(names[kind])

    root = entries.pop("root")
    if root != {"emoji", "eor"}:
        raise ValueError("Unexpected root collations")
    # The compiled ICU4X 2.4.0 CollationMetadataV1 provider has no
    # entries for these two tailorings. Avoid silent fallback to default
    # ordering when a caller chooses a value from the advertised list.
    entries["ln"].remove("phonetic")
    entries["ko"].remove("searchjl")
    rows = {"root": sorted(root)}
    for tag, values in entries.items():
        if not values:
            continue
        inherited = set(root)
        prefix = tag
        while "-" in prefix:
            prefix = prefix.rsplit("-", 1)[0]
            inherited.update(entries.get(prefix, ()))
        if values - inherited:
            rows[tag] = sorted(inherited | values)
    return rows


def table(name, rows):
    # A shared match arm for identical lists keeps the generated data small.
    groups = {}
    for key, values in sorted(rows.items()):
        groups.setdefault(tuple(dict.fromkeys(values)), []).append(key)
    yield f"pub(super) fn {name}(key: &str) -> Option<&'static [&'static str]> {{"
    yield "    match key {"
    for values, keys in sorted(groups.items()):
        patterns = " | ".join(map(json.dumps, keys))
        yield f"        {patterns} => Some(&{json.dumps(values)}),"
    yield "        _ => None,"
    yield "    }"
    yield "}"


CATEGORIES = ("other", "one", "two", "few", "many", "zero")


def plural_forms(item, field, default):
    values = [item.get(f"{field}-count-{key}", "") for key in CATEGORIES]
    values[0] = values[0] or default
    if any(any(ch in text for ch in "|\r\n") for text in values):
        raise ValueError("Unexpected delimiter in plural data")
    return "|".join(values).rstrip("|")


def currency_names(tables):
    # Group identical locale files and keep each dictionary in one static
    # string. The constructor looks up the ISO code once per formatter.
    yield "#[rustfmt::skip]"
    yield "pub(super) fn currency_names(locale: &str) -> Option<&'static str> {"
    yield "    match locale {"
    for rows, tags in sorted(tables.items()):
        tags = sorted(tags)
        labels = "\n        | ".join(
            " | ".join(map(json.dumps, tags[i:i+8])) for i in range(0, len(tags), 8)
        )
        row = json.dumps(rows, ensure_ascii=False)
        row = "".join(f"\\u{{{ord(c):x}}}" if ord(c) > 127 and not c.isprintable() else c for c in row)
        yield f"        {labels} => Some({row}),"
    yield "        _ => None,"
    yield "    }"
    yield "}"


def currency_symbols(rows):
    # Store the most frequent pair per ISO code once, then group locales
    # with identical exceptions. Missing codes display the ISO code itself.
    codes = sorted(set().union(*rows.values()))
    common = {}
    for code in codes:
        counts = Counter(row.get(code, (code, code)) for row in rows.values())
        common[code] = min(counts, key=lambda key: (-counts[key], key))

    groups = {}
    for tag, row in sorted(rows.items()):
        delta = tuple((key, *row.get(key, (key, key))) for key in codes
                      if row.get(key, (key, key)) != common[key])
        groups.setdefault(delta, []).append(tag)
        rebuilt = common | {code: (a, b) for code, a, b in delta}
        if any(rebuilt[key] != row.get(key, (key, key)) for key in codes):
            raise ValueError(f"Currency symbol mismatch for {tag}")

    def items(entries):
        for entry in entries:
            values = ", ".join(json.dumps(x, ensure_ascii=False) for x in entry)
            escaped = "".join(f"\\u{{{ord(c):x}}}" if ord(c) > 127 and not c.isprintable() else c for c in values)
            yield f"            ({escaped}),"

    yield "type CurrencyRow = (&'static str, &'static str, &'static str);"
    yield "#[rustfmt::skip]"
    yield "pub(super) fn currency_symbols(locale: &str) -> Option<&'static [CurrencyRow]> {"
    yield "    match locale {"
    for delta, tags in groups.items():
        patterns = "\n        | ".join(
            " | ".join(map(json.dumps, tags[i:i+8])) for i in range(0, len(tags), 8)
        )
        yield f"        {patterns} => Some(&["
        yield from items(delta)
        yield "        ]),"
    yield "        _ => None,"
    yield "    }"
    yield "}"
    yield "#[rustfmt::skip]"
    yield "pub(super) const COMMON_CURRENCIES: &[CurrencyRow] = &["
    yield from items((k, *v) for k, v in common.items() if v != (k, k))
    yield "];"


SIMPLE_UNITS = """
acre bit byte celsius centimeter day degree fahrenheit fluid-ounce foot gallon
gigabit gigabyte gram hectare hour inch kilobit kilobyte kilogram kilometer liter
megabit megabyte meter microsecond mile mile-scandinavian milliliter millimeter
millisecond minute month nanosecond ounce percent petabyte pound second stone terabit
terabyte week yard year
""".split()


def unit_tables(directory):
    # The first 45 columns are sanctioned simple units. Additional columns
    # provide dedicated CLDR patterns for common ratios and the generic per.
    ratios = ["kilometer-per-hour", "liter-per-kilometer", "meter-per-second",
              "mile-per-gallon", "mile-per-hour"]
    for keys in (SIMPLE_UNITS, ratios):
        if sorted(set(keys)) != keys:
            raise ValueError("Unit identifiers must be unique and sorted for binary search")
    names = SIMPLE_UNITS + ratios
    yield f"pub(super) const SIMPLE_UNITS: &[&str] = &{json.dumps(SIMPLE_UNITS)};"
    yield f"pub(super) const RATIOS: &[&str] = &{json.dumps(ratios)};"
    categories = CATEGORIES
    patterns = {}
    clocks = {}
    groups = {}
    with archive(directory, "cldr-units-full-49.0.0.tgz") as f:
        for member in sorted(f, key=lambda m: m.name):
            if not member.name.endswith("/units.json"):
                continue
            tag = member.name.split("/")[-2]
            data = json.load(f.extractfile(member))["main"][tag]["units"]
            clock = data["durationUnit-type-hms"]["durationUnitPattern"]
            if not re.fullmatch(r"hh?[:.]mm[:.]ss", clock):
                raise ValueError(clock)
            clocks.setdefault(clock, []).append(tag)
            indices = []
            for width in ("long", "short", "narrow"):
                units = {key.partition("-")[2]: value for key, value in data[width].items() if "-" in key}
                for name in names:
                    item = units[name]
                    values = [item.get("unitPattern-count-" + cat, "") for cat in categories]
                    values.append(item.get("perUnitPattern", ""))
                    if not values[0] or any("|" in text for text in values):
                        raise ValueError((tag, width, name))
                    text = "|".join(values).rstrip("|")
                    indices.append(patterns.setdefault(text, len(patterns)))
                text = data[width]["per"]["compoundUnitPattern"]
                indices.append(patterns.setdefault(text, len(patterns)))
            groups.setdefault(tuple(indices), []).append(tag)
    yield "#[rustfmt::skip]"
    yield "pub(super) fn duration_clock(locale: &str) -> Option<(bool, &'static str, &'static str)> {"
    yield "    match locale {"
    for clock, tags in sorted(clocks.items()):
        labels = "\n        | ".join(
            " | ".join(map(json.dumps, tags[i:i+8])) for i in range(0, len(tags), 8)
        )
        padded = "true" if clock.startswith("hh") else "false"
        yield f'        {labels} => Some(({padded}, "{clock[-6]}", "{clock[-3]}")),'
    yield "        _ => None,"
    yield "    }"
    yield "}"
    if len(patterns) > 65536:
        raise ValueError("Too many unit patterns")
    yield "#[rustfmt::skip]"
    yield "pub(super) const UNIT_PATTERNS: &[&str] = &["
    for text in patterns:
        row = json.dumps(text, ensure_ascii=False)
        row = "".join(f"\\u{{{ord(c):x}}}" if ord(c) > 127 and not c.isprintable() else c for c in row)
        yield f"    {row},"
    yield "];"
    yield "#[rustfmt::skip]"
    yield "pub(super) fn unit_rows(locale: &str) -> Option<&'static [u16]> {"
    yield "    match locale {"
    for indices, tags in groups.items():
        labels = "\n        | ".join(
            " | ".join(map(json.dumps, tags[i:i+8])) for i in range(0, len(tags), 8)
        )
        yield f"        {labels} => Some(&["
        for i in range(0, len(indices), 17):
            yield "            " + ", ".join(map(str, indices[i:i+17])) + ","
        yield "        ]),"
    yield "        _ => None,"
    yield "    }"
    yield "}"


def compact_tables(formats):
    groups = {}
    for key, values in sorted(formats.items()):
        rows = {}
        for field, text in values.items():
            number, category = field.split("-count-")
            power = len(number) - 1
            if number != "1" + "0" * power or "|" in text:
                raise ValueError((key, field, text))
            rows.setdefault(power, {})[category] = text.replace("''", "’").replace("'", "")
        records = []
        for power in range(3, max(rows) + 1):
            row = rows[power]
            categories = (*CATEGORIES, "1")
            # CLDR 49 corrections. Retain the crore unit (10^7) for
            # Bengali and the lakh (10^5) / crore boundary for Nepali.
            language, _, width = key.split(":")
            if language in ("bn", "bn-IN") and width == "short" and power in (10, 11):
                row = {cat: text.replace("0", "0" * (power - 6))
                       for cat, text in rows[7].items()}
            if language in ("ne", "ne-IN") and width == "long" and power in (6, 7, 8):
                unit = "लाख" if power == 6 else "करोड"
                digits = 2 if power == 6 else power - 6
                row = {cat: "0" * digits + " " + unit for cat in row}
            # A negative subpattern repeats the same placeholders. The
            # renderer handles signs separately from the compact affix.
            row = {cat: text.partition(";")[0] for cat, text in row.items()}
            pattern = row["other"]
            shift = 0 if pattern == "0" else power + 1 - pattern.count("0")
            values = "|".join(row.get(cat, "") for cat in categories).rstrip("|")
            records.append((shift, values))
        groups.setdefault(tuple(records), []).append(key)
    yield "#[rustfmt::skip]"
    yield "pub(super) fn compact(key: &str) -> Option<&'static [(i16, &'static str)]> {"
    yield "    match key {"
    for records, keys in groups.items():
        labels = "\n        | ".join(
            " | ".join(map(json.dumps, keys[i:i+4])) for i in range(0, len(keys), 4)
        )
        yield f"        {labels} => Some(&["
        for shift, text in records:
            row = json.dumps(text, ensure_ascii=False)
            row = "".join(f"\\u{{{ord(c):x}}}" if ord(c) > 127 and not c.isprintable() else c for c in row)
            yield f"            ({shift}, {row}),"
        yield "        ]),"
    yield "        _ => None,"
    yield "    }"
    yield "}"


def plural_test(clause):
    # CLDR 49 uses equality against integer ranges, with optional modulus.
    match = re.fullmatch(r"([nivfte])(?: % (\d+))? (!?=) ([.,0-9]+)", clause)
    if not match:
        raise ValueError(clause)
    operand, modulus, comparison, values = match.groups()
    intervals = []
    for value in values.split(","):
        start, _, end = value.partition("..")
        intervals.append((int(start), int(end or start)))
    modulo = int(modulus or 0)
    if (modulo and 1000000 % modulo) or max(end for _, end in intervals) >= 1000000:
        raise ValueError("Update the plural operand bound")
    return f"Condition(b'{operand}', {modulo}, {str(comparison == '!=').lower()}, &{intervals})"


def plural_tables(supplemental):
    yield "use super::rules::{Category::*, Condition, Rule, Range};"
    samples = set()
    # Plurals use their own component parents. The main nonlikelyScript
    # rule would incorrectly map pa-Arab to the root instead of pa.
    parents = supplemental("parentLocales")["plurals"]
    for ordinal, name, kind in [(False, "plurals", "cardinal"), (True, "ordinals", "ordinal")]:
        groups = {}
        data = supplemental(name)
        for tag, entries in sorted(data.items()):
            rules = []
            for category in ("zero", "one", "two", "few", "many", "other"):
                key = "pluralRule-count-" + category
                if key not in entries:
                    continue
                condition, *examples = entries[key].split("@")
                rules.append((category.title(), condition.strip()))
                for example in examples:
                    for part in example.strip().split(" ", 1)[1].split(","):
                        for value in part.strip().split("~"):
                            if value != "…":
                                samples.add((tag, ordinal, value, category.title()))
            groups.setdefault(tuple(rules), []).append(tag)
        yield "#[rustfmt::skip]"
        yield f"pub(super) fn {kind}(locale: &str) -> Option<&'static [Rule]> {{"
        yield "    match locale {"
        for rules, tags in groups.items():
            labels = sorted(tags + [child for child, parent in parents.items()
                                    if parent in tags and child not in data])
            keys = " | ".join(map(json.dumps, labels))
            yield f"        {keys} => Some(&["
            for category, condition in rules:
                terms = ["&[" + ", ".join(plural_test(x) for x in term.split(" and ")) + "]"
                         for term in condition.split(" or ") if term]
                yield f"            Rule({category}, &[{', '.join(terms)}]),"
            yield "        ]),"
        yield "        _ => None,"
        yield "    }"
        yield "}"
    groups = {}
    for tag, entries in sorted(supplemental("pluralRanges").items()):
        ranges = []
        for condition, category in sorted(entries.items()):
            _, _, start, _, end = condition.split("-")
            ranges.append((start.title(), end.title(), category.title()))
        groups.setdefault(tuple(ranges), []).append(tag)
    yield "#[rustfmt::skip]"
    yield "pub(super) fn plural_ranges(locale: &str) -> Option<&'static [Range]> {"
    yield "    match locale {"
    for ranges, tags in groups.items():
        labels = " | ".join(map(json.dumps, tags))
        yield f"        {labels} => Some(&["
        for start, end, result in ranges:
            yield f"            Range({start}, {end}, {result}),"
        yield "        ]),"
    yield "        _ => None,"
    yield "    }"
    yield "}"
    yield "#[cfg(test)]"
    yield "#[rustfmt::skip]"
    yield "pub(super) const PLURAL_SAMPLES: &[(&str, bool, &str, super::rules::Category)] = &["
    grouped = {}
    for tag, ordinal, value, category in sorted(samples):
        grouped.setdefault((tag, ordinal, category), []).append(value)
    for (tag, ordinal, category), values in grouped.items():
        yield f'    ("{tag}", {str(ordinal).lower()}, "{" ".join(values)}", {category}),'
    yield "];"


def list_tables(directory):
    groups = {}
    patterns = {}
    with archive(directory, "cldr-misc-full-49.0.0.tgz") as source:
        for member in source:
            if not member.name.endswith("/listPatterns.json"):
                continue
            tag = member.name.split("/")[-2]
            data = json.load(source.extractfile(member))["main"][tag]["listPatterns"]
            indices = []
            for kind in ("standard", "or", "unit"):
                for width in ("long", "short", "narrow"):
                    suffix = "" if width == "long" else "-" + width
                    items = data["listPattern-type-" + kind + suffix]
                    row = []
                    for field in ("start", "middle", "end", "2"):
                        pattern = items[field]
                        if not pattern.startswith("{0}") or pattern.count("{1}") != 1:
                            raise ValueError(pattern)
                        separator, after = pattern[3:].split("{1}")
                        if after and field in ("start", "middle"):
                            raise ValueError(pattern)
                        row.append(separator)
                        if field in ("end", "2"):
                            row.append(after)
                    indices.append(patterns.setdefault(tuple(row), len(patterns)))
            groups.setdefault(tuple(indices), []).append(tag)
    if len(patterns) > 65536:
        raise ValueError("List pattern index exceeds u16")
    yield "#[rustfmt::skip]"
    yield "pub(super) static LIST_PATTERNS: &[[&str; 6]] = &["
    for row in patterns:
        text = json.dumps(row, ensure_ascii=False)
        text = "".join(f"\\u{{{ord(c):x}}}" if ord(c) > 127 and not c.isprintable() else c for c in text)
        yield f"    {text},"
    yield "];"
    yield "#[rustfmt::skip]"
    yield "pub(super) fn list_indices(key: &str) -> Option<&'static [u16; 9]> {"
    yield "    match key {"
    for row, keys in sorted(groups.items()):
        keys.sort()
        labels = "\n        | ".join(
            " | ".join(map(json.dumps, keys[i:i+4])) for i in range(0, len(keys), 4)
        )
        yield f"        {labels} => Some(&{json.dumps(row)}),"
    yield "        _ => None,"
    yield "    }"
    yield "}"


def date_patterns(directory, rules):
    periods = {}
    intervals = {}
    date_labels = {}
    with archive(directory, "cldr-dates-full-49.0.0.tgz") as src:
        for member in src:
            if not member.name.endswith("/ca-gregorian.json"):
                continue
            tag = member.name.split("/")[-2]
            dates = json.load(src.extractfile(member))["main"][tag]["dates"]
            cal = dates["calendars"]["gregorian"]
            fallback = cal["dateTimeFormats"]["intervalFormats"]["intervalFormatFallback"]
            weekdays = cal["days"]["format"]
            days = [weekdays[w][day] for w in ("abbreviated", "narrow")
                    for day in ("sun", "mon", "tue", "wed", "thu", "fri", "sat")]
            months = [cal["months"]["format"]["narrow"][str(i)] for i in range(1, 13)]
            compact = cal["dateTimeFormats"]["intervalFormats"].get("yMMMd", {})
            shared = compact.get("d") == "MMM d" + fallback[3:-3] + "d, y" and compact.get("M") == "MMM d" + fallback[3:-3] + "MMM d, y"
            short = "yy" in cal["dateFormats"]["short"]
            key = (json.dumps(days + months, ensure_ascii=False), short, shared)
            date_labels.setdefault(key, []).append(tag)
            intervals.setdefault(fallback, []).append(tag)
            names = cal["dayPeriods"]["format"]
            schedule = rules.get(tag, rules.get(tag.split("-")[0], {}))
            rows = []
            for key, timing in sorted(schedule.items(), key=lambda item: "_at" not in item[1]):
                if key == "midnight" or key not in names["wide"]:
                    continue
                start = timing.get("_at", timing.get("_from"))
                end = timing.get("_before", start)
                assert start.endswith(":00") and end.endswith(":00")
                labels = [names[w].get(key, names["wide"][key])
                          for w in ("wide", "abbreviated", "narrow")]
                rows.append(f'({int(start[:2])},{int(end[:2])},{json.dumps(labels, ensure_ascii=False)})')
            if rows:
                periods.setdefault(",".join(rows), []).append(tag)
    yield "#[rustfmt::skip]"
    yield "pub(super) fn date_labels(tag: &str) -> Option<(&'static [&'static str; 26], bool, bool)> {"
    yield "    match tag {"
    for (names, short, shared), tags in sorted(date_labels.items()):
        keys = " | ".join(json.dumps(tag) for tag in sorted(tags))
        yield f"        {keys} => Some((&{names}, {str(short).lower()}, {str(shared).lower()})),"
    yield "        _ => None,"
    yield "    }"
    yield "}"
    yield "pub(super) type DayPeriod = (u8, u8, [&'static str; 3]);"
    for name, table, kind in [("day_periods", periods, "[DayPeriod]"),
                              ("date_interval", intervals, "str")]:
        yield "#[rustfmt::skip]"
        yield f"pub(super) fn {name}(tag: &str) -> Option<&'static {kind}> {{"
        yield "    match tag {"
        for record, tags in sorted(table.items()):
            keys = " | ".join(json.dumps(tag) for tag in sorted(tags))
            value = f"&[{record}]" if kind != "str" else json.dumps(record, ensure_ascii=False)
            yield f"        {keys} => Some({value}),"
        yield "        _ => None,"
        yield "    }"
        yield "}"


def relative_tables(directory):
    # Types are in the same order as the Rust relative time formatter.
    strings = {"": 0}
    patterns = {}
    locales = {}
    with archive(directory, "cldr-dates-full-49.0.0.tgz") as archive_data:
        for member in archive_data:
            if not member.name.endswith("/dateFields.json"):
                continue
            tag = member.name.split("/")[-2]
            fields = json.load(archive_data.extractfile(member))["main"][tag]["dates"]["fields"]
            indices = []
            for unit in ("second", "minute", "hour", "day", "week", "month", "quarter", "year"):
                for suffix in ("", "-short", "-narrow"):
                    field = fields[unit + suffix]
                    row = [field.get(f"relative-type-{n}", "") for n in range(-2, 4)]
                    for direction in ("past", "future"):
                        values = field["relativeTime-type-" + direction]
                        other = values["relativeTimePattern-count-other"]
                        for category in ("zero", "one", "two", "few", "many", "other"):
                            row.append(values.get("relativeTimePattern-count-" + category, other))
                    record = tuple(strings.setdefault(s, len(strings)) for s in row)
                    indices.append(patterns.setdefault(record, len(patterns)))
            locales.setdefault(tuple(indices), []).append(tag)
    if max(len(patterns), len(strings)) > 65536:
        raise ValueError("Relative time data exceeds u16")
    yield "#[rustfmt::skip]"
    yield "pub(super) static RELATIVE_TEXT: &[&str] = &["
    for value in strings:
        text = json.dumps(value, ensure_ascii=False)
        text = "".join(f"\\u{{{ord(c):x}}}" if ord(c) > 127 and not c.isprintable() else c for c in text)
        yield f"    {text},"
    yield "];"
    yield "#[rustfmt::skip]"
    yield "pub(super) static RELATIVE_ROWS: &[[u16; 18]] = &["
    for row in patterns:
        yield f"    {json.dumps(row)},"
    yield "];"
    yield "#[rustfmt::skip]"
    yield "pub(super) fn relative_indices(key: &str) -> Option<&'static [u16; 24]> {"
    yield "    match key {"
    for row, keys in sorted(locales.items()):
        labels = " | ".join(map(json.dumps, sorted(keys)))
        yield f"        {labels} => Some(&{json.dumps(row)}),"
    yield "        _ => None,"
    yield "    }"
    yield "}"


def supported(name, keys):
    yield "#[rustfmt::skip]"
    yield f"pub(super) const {name}: &[&str] = &["
    values = sorted(set(keys))
    for i in range(0, len(values), 8):
        yield "    " + json.dumps(values[i:i+8])[1:-1] + ","
    yield "];"


def display_tables(directory):
    # Share identical translations among locales. Keep fields separate
    # because regional variants often change just one set of names.
    groups = {}
    categories = {"languages": "language", "scripts": "script", "territories": "region", "variants": "variant"}
    calendars = {"gregorian": "gregory", "ethiopic-amete-alem": "ethioaa"}
    with archive(directory, "cldr-localenames-full-49.0.0.tgz") as src:
        for member in src:
            name = Path(member.name).stem
            if name not in categories and name != "localeDisplayNames":
                continue
            tag = member.name.split("/")[-2]
            data = json.load(src.extractfile(member))["main"][tag]["localeDisplayNames"]
            if name in categories:
                values = data[name]
                groups.setdefault(categories[name], {})[tag] = values
            else:
                groups.setdefault("pattern", {})[tag] = data["localeDisplayPattern"]
                values = data.get("types", {}).get("calendar", {})
                groups.setdefault("calendar", {})[tag] = {
                    calendars.get(k, k): v for k, v in values.items() if isinstance(v, str)
                }
    with archive(directory, "cldr-dates-full-49.0.0.tgz") as src:
        for member in src:
            if not member.name.endswith("/dateFields.json"):
                continue
            tag = member.name.split("/")[-2]
            fields = json.load(src.extractfile(member))["main"][tag]["dates"]["fields"]
            values = {}
            for key in ("era", "year", "quarter", "month", "week", "weekday", "day", "dayperiod", "hour", "minute", "second", "zone"):
                for suffix in ("", "-short", "-narrow"):
                    item = fields.get(key + suffix, {})
                    if "displayName" in item:
                        values[key + suffix] = item["displayName"]
            groups.setdefault("date_field", {})[tag] = values
    with archive(directory, "cldr-numbers-full-49.0.0.tgz") as src:
        for member in src:
            if not member.name.endswith("/currencies.json"):
                continue
            tag = member.name.split("/")[-2]
            currencies = json.load(src.extractfile(member))["main"][tag]["numbers"]["currencies"]
            groups.setdefault("currency", {})[tag] = {
                code: item["displayName"] for code, item in currencies.items() if "displayName" in item
            }
    for category, tables in sorted(groups.items()):
        rows = {}
        for tag, entries in sorted(tables.items()):
            values = []
            for key, text in sorted(entries.items()):
                if not isinstance(text, str):
                    continue
                if any(c in key + text for c in "\t\r\n"):
                    raise ValueError((tag, key, text))
                values.append(key + "\t" + text)
            if not values:
                continue
            rows.setdefault("\n".join(values), []).append(tag)
        yield "#[rustfmt::skip]"
        yield f"pub(super) fn display_{category}(locale: &str) -> Option<&'static str> {{"
        yield "    match locale {"
        for row, tags in rows.items():
            labels = " | ".join(map(json.dumps, tags))
            text = json.dumps(row, ensure_ascii=False)
            text = "".join(f"\\u{{{ord(c):x}}}" if ord(c) > 127 and not c.isprintable() else c for c in text)
            yield f"        {labels} => Some({text}),"
        yield "        _ => None,"
        yield "    }"
        yield "}"


def generate(directory):
    with archive(directory, "cldr-core-49.0.0.tgz") as core:
        def supplemental(name):
            path = f"package/supplemental/{name}.json"
            key = {"plurals": "plurals-type-cardinal", "ordinals": "plurals-type-ordinal",
                   "dayPeriods": "dayPeriodRuleSet", "pluralRanges": "plurals"}.get(name, name)
            return json.load(core.extractfile(path))["supplemental"][key]

        notice = core.extractfile("package/LICENSE").read().decode()
        yield "// Generated by tools/locale_tables.py from CLDR 49.0.0."
        yield from ("// " + line if line else "//" for line in notice.splitlines())
        yield from plural_tables(supplemental)
        for line in date_patterns(directory, supplemental("dayPeriods")):
            yield "".join(f"\\u{{{ord(c):x}}}" if ord(c) > 127 and not c.isprintable() else c for c in line)
        available = json.load(core.extractfile("package/availableLocales.json"))
        defaults = json.load(core.extractfile("package/defaultContent.json"))
        locales = set(available["availableLocales"]["full"]) | set(defaults["defaultContent"])
        locales.discard("und")
        # ECMA-402 includes short language-region forms for script variants.
        for tag in list(locales):
            parts = tag.split("-")
            if len(parts) == 3 and len(parts[1]) == 4 and len(parts[2]) in (2, 3):
                locales.add(f"{parts[0]}-{parts[2]}")
        tags = sorted(locales)
        yield "#[rustfmt::skip]"
        yield "pub(super) const AVAILABLE: &[&str] = &["
        for start in range(0, len(tags), 8):
            yield "    " + json.dumps(tags[start:start + 8])[1:-1] + ","
        yield "];"
        calendars = supplemental("calendarPreferenceData")
        for key, values in calendars.items():
            calendars[key] = ["gregory" if x == "gregorian" else x for x in values]
        yield from table("calendars", calendars)
        cycles = {"h": "h12", "H": "h23", "K": "h11", "k": "h24"}
        hours = {}
        for key, data in supplemental("timeData").items():
            patterns = [data["_preferred"], *data["_allowed"].split()]
            hours[key] = [cycles[x[0]] for x in patterns]
        yield from table("hours", hours)
        systems = supplemental("numberingSystems")
        yield from supported("NUMBERING_SYSTEMS", (k for k, v in systems.items() if v["_type"] == "numeric"))
        yield "pub(super) fn digits(key: &str) -> Option<&'static str> {"
        yield "    match key {"
        for key, system in sorted(systems.items()):
            if system["_type"] == "numeric":
                digits = system["_digits"]
                assert len(digits) == 10 and len(set(digits)) == 10
                yield f'        "{key}" => Some("{digits}"),'
        yield "        _ => None,"
        yield "    }"
        yield "}"
        fractions = supplemental("currencyData")["fractions"]
        grouped = {}
        for code, value in fractions.items():
            grouped.setdefault(int(value["_digits"]), []).append(code)
        yield "pub(super) fn currency_digits(code: &str) -> i16 {"
        yield "    match code {"
        default = int(fractions["DEFAULT"]["_digits"])
        for size, codes in sorted(grouped.items()):
            if size != default:
                keys = " | ".join(map(json.dumps, sorted(codes)))
                yield f"        {keys} => {size},"
        yield f"        _ => {default},"
        yield "    }"
        yield "}"

    yield from display_tables(directory)
    yield from relative_tables(directory)
    yield from list_tables(directory)
    yield from unit_tables(directory)
    with archive(directory, "cldr-numbers-full-49.0.0.tgz") as numbers:
        entries = {}
        symbols = {}
        currencies = {}
        localized_names = {}
        compact = {}
        for member in numbers:
            if member.name.endswith("/currencies.json"):
                tag = member.name.split("/")[-2]
                data = json.load(numbers.extractfile(member))["main"][tag]["numbers"]
                rows = []
                for code, info in sorted(data["currencies"].items()):
                    if len(code) != 3 or not code.isascii() or not code.isupper():
                        raise ValueError(f"Invalid currency identifier {code}")
                    forms = plural_forms(info, "displayName", info.get("displayName", code))
                    if forms != code:
                        rows.append(code + forms)
                localized_names.setdefault("\n".join(rows), []).append(tag)
                currencies[tag] = {
                    code: (info.get("symbol", code), info.get("symbol-alt-narrow", info.get("symbol", code)))
                    for code, info in data["currencies"].items()
                }
            if not member.name.endswith("/numbers.json"):
                continue
            tag = member.name.split("/")[-2]
            data = json.load(numbers.extractfile(member))["main"][tag]["numbers"]
            for k, sym in data.items():
                if not k.startswith("symbols-numberSystem-"):
                    continue
                system = k.removeprefix("symbols-numberSystem-")
                fields = ("decimal", "group", "minusSign", "plusSign", "nan",
                          "infinity", "percentSign", "exponential")
                row = [sym[name] for name in fields]
                row.append(data["minimumGroupingDigits"])
                for style in ("decimal", "percent", "currency"):
                    formats = data[f"{style}Formats-numberSystem-{system}"]
                    row.append(formats["standard"])
                    if style == "currency":
                        row.append(formats.get("accounting", formats["standard"]))
                        row.append(plural_forms(formats, "unitPattern", "{0} {1}"))
                misc = data[f"miscPatterns-numberSystem-{system}"]
                separator = misc["range"].removeprefix("{0}").removesuffix("{1}")
                approximation = misc["approximately"].removesuffix("{0}")
                if any(char in separator + approximation for char in "{}"):
                    raise ValueError(f"Unexpected range pattern for {tag}:{system}")
                row.extend([separator, approximation])
                symbols[f"{tag}:{system}"] = row
                decimal = data[f"decimalFormats-numberSystem-{system}"]
                for width in ("short", "long"):
                    compact[f"{tag}:{system}:{width}"] = decimal[width]["decimalFormat"]
            names = [data["defaultNumberingSystem"], *data.get("otherNumberingSystems", {}).values()]
            entries[tag] = [x for x in names if systems[x]["_type"] == "numeric"]
        # Drop only rows identical to their nearest available prefix.
        distinct = {}
        for tag, values in entries.items():
            parent = tag
            while "-" in parent:
                parent = parent.rsplit("-", 1)[0]
                if parent in entries:
                    break
            fallback = entries[parent] if parent != tag and parent in entries else ["latn"]
            if list(dict.fromkeys(values)) != list(dict.fromkeys(fallback)):
                distinct[tag] = list(dict.fromkeys(values))
        for tag, values in entries.items():
            prefix = tag
            while prefix not in distinct and "-" in prefix:
                prefix = prefix.rsplit("-", 1)[0]
            if distinct.get(prefix, ["latn"]) != list(dict.fromkeys(values)):
                raise ValueError(f"Number system mismatch for {tag}")
        yield from compact_tables(compact)
        yield from currency_names(localized_names)
        # Enumerate codes with a display name in the default data locale.
        # Some local files also include codes without an English name.
        yield from supported("CURRENCIES", currencies["en"])
        yield from currency_symbols(currencies)
        yield from table("numbers", distinct)
        yield "#[rustfmt::skip]"
        yield "pub(super) fn symbols(key: &str) -> Option<&'static [&'static str; 16]> {"
        yield "    match key {"
        groups = {}
        for key, values in sorted(symbols.items()):
            groups.setdefault(tuple(values), []).append(key)
        for values, keys in sorted(groups.items()):
            patterns = "\n        | ".join(
                " | ".join(map(json.dumps, keys[i:i+6])) for i in range(0, len(keys), 6)
            )
            row = json.dumps(values, ensure_ascii=False)
            row = "".join(f"\\u{{{ord(c):x}}}" if ord(c) > 127 and not c.isprintable() else c for c in row)
            yield f"        {patterns} => Some(&{row}),"
        yield "        _ => None,"
        yield "    }"
        yield "}"

    with archive(directory, "core.zip") as core:
        rows = collations(core)
        yield from supported("COLLATIONS", (k for values in rows.values() for k in values))
        yield from table("collations", rows)

    with archive(directory, "tzdata2026f.tar.gz") as tz:
        # zone.tab preserves country-specific link names for regions that
        # share a post-1970 time history with another country.
        zones = {}
        for line in tz.extractfile("zone.tab").read().decode().splitlines():
            if line and not line.startswith("#"):
                region, _, zone, *_ = line.split("\t")
                zones.setdefault(region, []).append(zone)
        yield "// IANA tzdata 2026f (public domain), ECMA-402 section 6.5."
        primary = {name for values in zones.values() for name in values}
        links = {}
        files = ("africa", "antarctica", "asia", "australasia", "europe",
                 "northamerica", "southamerica", "etcetera", "factory", "backward")
        for name in files:
            for line in tz.extractfile(name).read().decode().splitlines():
                parts = line.split("#", 1)[0].split()
                if parts and parts[0] == "Zone":
                    primary.add(parts[1])
                elif parts and parts[0] == "Link":
                    links[parts[2]] = parts[1]
        # Use the country-specific target where the default build merged
        # several countries with identical post-1970 transitions.
        for line in tz.extractfile("backzone").read().decode().splitlines():
            line = line.removeprefix("#PACKRATLIST zone.tab ")
            parts = line.split("#", 1)[0].split()
            if parts and parts[0] == "Link" and parts[1] in primary:
                links[parts[2]] = parts[1]
        # ECMA-402 section 6.5 uses the Svalbard identifier for Jan Mayen.
        links["Atlantic/Jan_Mayen"] = "Arctic/Longyearbyen"
        primary.add("UTC")
        for name in ("Etc/UTC", "Etc/GMT", "GMT"):
            primary.discard(name)
            links[name] = "UTC"
        yield from supported("TIME_ZONES", primary)
        yield "pub(super) fn primary_zone(name: &'static str) -> &'static str {"
        yield "    match name {"
        for name in sorted(links.keys() - primary):
            target = links[name]
            seen = {name}
            while target not in primary:
                if target in seen:
                    raise ValueError(f"Circular time zone link {name}")
                seen.add(target)
                target = links[target]
            yield f'        "{name}" => "{target}",'
        yield "        _ => name,"
        yield "    }"
        yield "}"
        yield from table("zones", {k: sorted(v) for k, v in zones.items()})


if __name__ == "__main__":
    target = OUTPUT / "data.rs"
    data = "\n".join(generate(Path(sys.argv[1]))) + "\n"
    formatted = subprocess.run(["rustfmt", "--edition", "2024"], input=data,
                               capture_output=True, encoding="utf-8", check=True)
    target.write_text(formatted.stdout, encoding="utf-8")
