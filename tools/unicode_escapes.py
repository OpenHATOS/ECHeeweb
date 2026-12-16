"""Build matcher test inputs from pinned Test262 and the Unicode Character Database.

Download https://www.unicode.org/Public/{version}.0.0/ucd/UCD.zip as
ucd17.zip and ucd18.zip. Use the directory with both files as the second argument.
"""
import hashlib
import re
import subprocess
import sys
import zipfile
from collections import defaultdict
from pathlib import Path

PIN = "3cd87557820ed0ddc5570f4ce0db09b7dc45e8d9"
HASHES = {
    17: "2066d1909b2ea93916ce092da1c0ee4808ea3ef8407c94b4f14f5b7eb263d28e",
    18: "7b3e555514060b92290d154f53655c5eb0fa62b16eb04c03434ff72d1a66a0d8",
}
ALL = (1 << 0x110000) - 1


def interval(start, end):
    return ((1 << (end - start + 1)) - 1) << start


def rows(db, name):
    for line in db.read(name + ".txt").decode().splitlines():
        data = line.partition("#")[0].strip()
        if data:
            yield [value.strip() for value in data.split(";")]


def ranges(db, name):
    for span, prop, *_ in rows(db, name):
        ends = span.split("..")
        yield interval(int(ends[0], 16), int(ends[-1], 16)), prop


def database(path, version):
    if hashlib.sha256(path.read_bytes()).hexdigest() != HASHES[version]:
        raise ValueError(f"Wrong Unicode {version} archive")
    props = defaultdict(int, ASCII=interval(0, 127), Any=ALL)
    with zipfile.ZipFile(path) as db:
        aliases = {(kind, key): value for kind, key, value, *_ in rows(db, "PropertyValueAliases")}
        for filename in ("DerivedCoreProperties", "PropList", "extracted/DerivedBinaryProperties",
                         "emoji/emoji-data", "DerivedNormalizationProps"):
            for bits, prop in ranges(db, filename):
                if filename != "DerivedNormalizationProps" or prop == "Changes_When_NFKC_Casefolded":
                    props[prop] |= bits
        for bits, gc in ranges(db, "extracted/DerivedGeneralCategory"):
            for key in [gc, gc[0]] + (["LC"] if gc in ("Ll", "Lu", "Lt") else []):
                props["General_Category_-_" + aliases["gc", key]] |= bits
        props["Assigned"] = ALL ^ props["General_Category_-_Unassigned"]
        scripts = defaultdict(int, Unknown=ALL)
        for bits, name in ranges(db, "Scripts"):
            scripts["Unknown"] &= ~bits
            scripts[name] |= bits
        # Script_Extensions defaults to Script except where an explicit list replaces it.
        overrides = 0
        for bits, names in ranges(db, "ScriptExtensions"):
            overrides |= bits
            for key in names.split():
                props["Script_Extensions_-_" + aliases["sc", key]] |= bits
        for name, bits in scripts.items():
            props["Script_-_" + name] = bits
            props["Script_Extensions_-_" + name] |= bits & ~overrides
    return dict(props)


def fixture(table):
    bits = 0
    for lo, hi in re.findall(r"0x([0-9A-F]+)(?:, 0x([0-9A-F]+))?", table):
        bits |= interval(int(lo, 16), int(hi or lo, 16))
    return bits


def encode(bits):
    # Encode each run of set bits as an inclusive range.
    spans = []
    while bits:
        start = (bits & -bits).bit_length() - 1
        carry = bits + (1 << start)
        end = (carry & -carry).bit_length() - 2
        spans.append(f"{start}-{end}")
        bits &= carry
    return ",".join(spans)


def main(repo, directory):
    def git(*args):
        return subprocess.check_output(["git", "-C", repo, *args], text=True)

    old, current = [database(directory / f"ucd{v}.zip", v) for v in HASHES]
    paths = git("ls-tree", "--name-only", PIN, "test/built-ins/RegExp/CharacterClassEscapes/",
                "test/built-ins/RegExp/property-escapes/generated/").splitlines()
    changed = 0
    for path in sorted(p for p in paths if p.endswith(".js")):
        name = Path(path).stem
        source = git("show", f"{PIN}:{path}")
        is_class = "/CharacterClassEscapes/" in path
        if not is_class and old[name] != current[name]:
            changed += 1
        for block in source.split("= buildString(")[1:]:
            table, tests = block.split(");", 1)
            bits = fixture(table)
            patterns = re.findall(r"^(?:  |const \w+ = )/(.+/[uv]?)[,;]$", tests, re.M)
            if not patterns:
                raise ValueError(path)
            if not is_class:
                complement = ALL if patterns[0].startswith(r"^\P") else 0
                if bits != old[name] ^ complement:
                    raise ValueError(f"Unicode 17 fixture mismatch: {path}")
                bits = current[name] ^ complement
            print(name, " ".join(patterns), encode(bits), sep="\t")
    print(f"{changed} property tables differ between Unicode 17 and 18", file=sys.stderr)


if __name__ == "__main__":
    main(Path(sys.argv[1]), Path(sys.argv[2]))
