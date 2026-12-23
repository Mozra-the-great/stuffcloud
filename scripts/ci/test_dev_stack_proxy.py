#!/usr/bin/env python3
"""The development stack trusts exactly one proxy: the fixed address of `caddy` (#334, #342).

The smoke test shows the effect on the running stack; this one says no without Docker, as soon as
`compose.dev.yml` trusts a network, a second address or another one than Caddy's.

    python3 -m unittest discover -s scripts/ci -p "test_*.py"
"""
from __future__ import annotations

import ipaddress
import pathlib
import re
import unittest

COMPOSE = pathlib.Path(__file__).resolve().parents[2] / "compose.dev.yml"


def service(text: str, name: str) -> str:
    """The lines of one service of the compose file."""
    found = re.search(rf"^  {name}:\n((?:    .*\n|\n)+)", text, re.MULTILINE)
    assert found is not None, name
    return found.group(1)


def values(text: str, key: str) -> list[str]:
    return re.findall(rf"^\s+{key}: (\S+)\s*$", text, re.MULTILINE)


class TrustedProxyTests(unittest.TestCase):
    def setUp(self) -> None:
        self.text = COMPOSE.read_text(encoding="utf-8")

    def test_only_the_address_of_caddy_is_trusted(self) -> None:
        caddy = values(service(self.text, "caddy"), "ipv4_address")
        self.assertEqual(len(caddy), 1)
        # A single address: this raises for a network or a list.
        self.assertEqual(str(ipaddress.ip_address(caddy[0])), caddy[0])
        self.assertEqual(values(service(self.text, "app"), "STUFFCLOUD_TRUSTED_PROXIES"), caddy)
        # No other service names proxies or has a fixed address.
        self.assertEqual(self.text.count("STUFFCLOUD_TRUSTED_PROXIES: "), 1)
        self.assertEqual(self.text.count("ipv4_address: "), 1)

    def test_no_other_container_can_get_that_address(self) -> None:
        caddy = ipaddress.ip_address(values(self.text, "ipv4_address")[0])
        (subnet,) = re.findall(r"^\s+- subnet: (\S+)$", self.text, re.MULTILINE)
        (handed_out,) = values(self.text, "ip_range")
        self.assertIn(caddy, ipaddress.ip_network(subnet))
        self.assertNotIn(caddy, ipaddress.ip_network(handed_out))


if __name__ == "__main__":
    unittest.main()
