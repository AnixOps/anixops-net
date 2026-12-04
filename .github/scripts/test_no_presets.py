#!/usr/bin/env python3
"""Regression coverage for the catalog URL exception, run by CI."""

import unittest
from pathlib import Path

import no_presets


class CatalogTests(unittest.TestCase):
    def test_catalogs_and_extra_urls(self):
        for path, language in no_presets.CATALOGS.items():
            with self.subTest(path=path):
                text = Path(path).read_text(encoding="utf-8")
                allowed = no_presets.catalog_url_positions(text, language)
                self.assertEqual(len(allowed), 2)
                self.assertEqual({m.start() for m in no_presets.LIST_URL.finditer(text)}, allowed)
                extra = text + '\nlet extra = "https://raw.githubusercontent.com/example/rules/list.txt"\n'
                self.assertEqual(len({m.start() for m in no_presets.LIST_URL.finditer(extra)} -
                                     no_presets.catalog_url_positions(extra, language)), 1)
                self.assertFalse(no_presets.catalog_url_positions(text.replace('"geoip-cn"', '"geoip-us"', 1), language))
                self.assertFalse(no_presets.catalog_url_positions(text.replace('china.txt', 'other.txt', 1), language))
                self.assertFalse(no_presets.catalog_url_positions(text.replace('"geoip-cn"', '"geosite-cn"', 1), language))
                duplicate = text.replace('"geoip-cn"', '"geoip-cn", "geoip-cn"', 1)
                self.assertFalse(no_presets.catalog_url_positions(duplicate, language))


if __name__ == "__main__":
    unittest.main()
