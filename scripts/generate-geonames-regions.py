#!/usr/bin/env python3
"""Build the offline supplier location suggestion index from GeoNames dumps.

The generated JSON intentionally contains geographic suggestions only. It does not
claim that a proxy supplier currently has stock in any listed location.
"""

from __future__ import annotations

import argparse
import csv
import json
from collections import defaultdict
from pathlib import Path
from zipfile import ZipFile


def load_admin1(path: Path) -> dict[str, str]:
    names: dict[str, str] = {}
    with path.open("r", encoding="utf-8", newline="") as handle:
        for row in csv.reader(handle, delimiter="\t"):
            if len(row) < 3:
                continue
            code, name, ascii_name = (value.strip() for value in row[:3])
            if code and (ascii_name or name):
                names[code] = ascii_name or name
    return names


def build_index(admin_path: Path, cities_path: Path) -> dict[str, dict[str, list[str]]]:
    admin_names = load_admin1(admin_path)
    index: dict[str, dict[str, set[str]]] = defaultdict(lambda: defaultdict(set))
    with ZipFile(cities_path) as archive:
        with archive.open("cities1000.txt") as handle:
            for raw_line in handle:
                row = raw_line.decode("utf-8", errors="replace").rstrip("\r\n").split("\t")
                if len(row) < 11:
                    continue
                country_code = row[8].strip().upper()
                admin_code = row[10].strip()
                city_name = row[2].strip() or row[1].strip()
                if not country_code or not admin_code or not city_name:
                    continue
                admin_name = admin_names.get(f"{country_code}.{admin_code}")
                if admin_name:
                    index[country_code][admin_name].add(city_name)

    return {
        country: {
            region: sorted(cities, key=lambda value: (value.casefold(), value))
            for region, cities in sorted(regions.items(), key=lambda item: (item[0].casefold(), item[0]))
        }
        for country, regions in sorted(index.items())
    }


def main() -> None:
    parser = argparse.ArgumentParser()
    parser.add_argument("--admin1", type=Path, required=True)
    parser.add_argument("--cities", type=Path, required=True)
    parser.add_argument("--output", type=Path, required=True)
    args = parser.parse_args()
    result = build_index(args.admin1, args.cities)
    args.output.parent.mkdir(parents=True, exist_ok=True)
    args.output.write_text(
        json.dumps(result, ensure_ascii=False, separators=(",", ":")) + "\n",
        encoding="utf-8",
    )


if __name__ == "__main__":
    main()
