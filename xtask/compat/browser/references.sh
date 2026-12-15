#!/usr/bin/env bash
# Explicit acquisition for the x86-64 Linux test job. Use a fresh directory.
set -euo pipefail
pins=$(realpath "$(dirname "$0")/../pins.toml")
mkdir "$1"
cd "$1"
fetch() {
  curl --proto '=https' --proto-redir '=https' --max-time 240 --fail --silent --show-error --location "$1" -o "$2"
  printf '%s  %s\n' "$3" "$2" | sha256sum -c -
}
python3 - "$pins" <<'PY' > archives
import sys, tomllib
with open(sys.argv[1],"rb") as f:
    for item in tomllib.load(f)["runner"]:
        if item["id"] in ("chrome","firefox"):
            print(item["artifact"],item["id"],item["sha256"])
PY
while read -r url file sha; do
  fetch "$url" "$file.archive" "$sha"
done < archives
fetch https://storage.googleapis.com/chrome-for-testing-public/159.0.8154.59/linux64/chromedriver-linux64.zip chrome-driver.zip 2c0b1f0fb3d0cbbdbb53616616c28826126e50edf83ef6f52f2688278f8c5c17
fetch https://github.com/mozilla/geckodriver/releases/download/v0.37.1/geckodriver-v0.37.1-linux64.tar.gz firefox-driver.tgz e815130ea95983e162ae91843b48d3a3ce991735635fce83a647afde21e09f7e
unzip -q chrome.archive
unzip -q chrome-driver.zip
tar -xf firefox.archive
tar -xzf firefox-driver.tgz
