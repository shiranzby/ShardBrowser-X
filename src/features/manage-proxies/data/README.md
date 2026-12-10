# Offline location suggestions

`geonames-regions.json` is an offline geographic suggestion index for supplier forms. It maps an uppercase ISO 3166-1 alpha-2 country code to English or ASCII admin-1 region names and city names.

The index was generated on 2026-11-21 from the official GeoNames exports:

- [`admin1CodesASCII.txt`](https://download.geonames.org/export/dump/admin1CodesASCII.txt)
- [`cities1000.zip`](https://download.geonames.org/export/dump/cities1000.zip)

The conversion is reproducible with `scripts/generate-geonames-regions.py`. The source rows are filtered to cities with a resolved admin-1 code and a non-empty English/ASCII name, then deduplicated and sorted. The data contains geographic suggestions only. It does not represent a supplier's live inventory, availability, account entitlement, or proxy exit result. A supplier may accept a different spelling or reject a location even when it appears here.

GeoNames data is licensed under [Creative Commons Attribution 4.0](https://creativecommons.org/licenses/by/4.0/). This product redistributes a transformed subset. The display names remain GeoNames English/ASCII names, and the data was filtered, deduplicated, sorted, and converted to the product JSON shape.

Sanity checks from the source data include `EG → Cairo → Cairo`, `EG` with 27 resolved regions, and `US → Louisiana → New Orleans`. Cairo's source city row is GeoNames ID `360630`, and the Cairo admin-1 row is `EG.11`.
