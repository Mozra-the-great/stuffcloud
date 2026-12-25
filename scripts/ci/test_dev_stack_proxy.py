#!/usr/bin/env python3
"""The development stack trusts one proxy at each place: `app` the fixed address of `caddy` (#334, #342), `caddy` the one of
`connector` (#104).

The smoke test shows the effect on the running stack; this one says no without Docker, as soon as
`compose.dev.yml` trusts a network, a second address or another one than Caddy's, or `Caddyfile.dev` more than the connector.

    python3 -m unittest discover -s scripts/ci -p "test_*.py"
"""
from __future__ import annotations

import ipaddress
import pathlib
import re
import unittest

ROOT = pathlib.Path(__file__).resolve().parents[2]
COMPOSE = ROOT / "compose.dev.yml"
CADDYFILE = ROOT / "docker" / "caddy" / "Caddyfile.dev"


def service(text: str, name: str) -> str:
    """The lines of one service of the compose file."""
    found = re.search(rf"^  {name}:\n((?:    .*\n|\n)+)", text, re.MULTILINE)
    assert found is not None, name
    return found.group(1)


def networks(text: str) -> list[str]:
    """The networks of a service; `default` when it names none, as Docker does."""
    found = re.search(r"^    networks:\n((?:      .*\n|\n)+)", text, re.MULTILINE)
    return ["default"] if found is None else re.findall(r"^      (\w[\w-]*):", found.group(1), re.MULTILINE)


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
        # No other service names proxies, and only the connector has a fixed address too.
        self.assertEqual(self.text.count("STUFFCLOUD_TRUSTED_PROXIES: "), 1)
        connector = values(service(self.text, "connector"), "ipv4_address")
        self.assertEqual(len(connector), 1)
        self.assertNotEqual(connector, caddy)
        self.assertEqual(self.text.count("ipv4_address: "), 2)

    def test_caddy_believes_only_the_connector(self) -> None:
        (connector,) = values(service(self.text, "connector"), "ipv4_address")
        trusted = re.findall(r"^\s*trusted_proxies (.+)$", CADDYFILE.read_text(encoding="utf-8"), re.MULTILINE)
        self.assertEqual(trusted, [f"static {connector}/32"])

    def test_no_other_container_can_get_these_addresses(self) -> None:
        (subnet,) = re.findall(r"^\s+- subnet: (\S+)$", self.text, re.MULTILINE)
        (handed_out,) = values(self.text, "ip_range")
        for address in map(ipaddress.ip_address, values(self.text, "ipv4_address")):
            self.assertIn(address, ipaddress.ip_network(subnet))
            self.assertNotIn(address, ipaddress.ip_network(handed_out))


class EdgeNetworkTests(unittest.TestCase):
    """`edge` is the one process that the internet can reach. Taken over, it reaches nothing but Caddy (HT-11, ADR 0060)."""

    def setUp(self) -> None:
        self.text = COMPOSE.read_text(encoding="utf-8")
        services = re.search(r"^services:\n((?:  .*\n|\n|#.*\n)+)", self.text, re.MULTILINE)
        assert services is not None
        self.names = re.findall(r"^  ([\w-]+):$", services.group(1), re.MULTILINE)

    def test_only_caddy_shares_a_network_with_edge(self) -> None:
        self.assertEqual(self.names, ["caddy", "connector", "app", "edge", "mailpit"])
        found = {name: networks(service(self.text, name)) for name in self.names}
        self.assertEqual(found.pop("edge"), ["edge"])
        self.assertEqual(found.pop("caddy"), ["default", "edge"])
        self.assertEqual(found, {name: ["default"] for name in ("connector", "app", "mailpit")})

    def test_that_network_has_no_way_out(self) -> None:
        self.assertRegex(self.text, r"(?m)^networks:\n(?:  .*\n)*?  edge:\n    internal: true\n")

    def test_edge_publishes_no_port(self) -> None:
        self.assertNotIn("ports:", service(self.text, "edge"))


if __name__ == "__main__":
    unittest.main()
