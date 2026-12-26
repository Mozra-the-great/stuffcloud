"""Clients that say half of something, behind the real Caddy and before the real app (#541, ADR 0070).

    cargo build -p stuffcloud-app
    STUFFCLOUD_CADDY=/path/to/caddy python3 -m unittest discover -s tests/serving

For the app all of them come from one address, the one of Caddy. The bounds themselves have tests in crates/app; here is what they do together
with a proxy that has connections and patience of its own.
"""
from __future__ import annotations

import http.client
import re
import socket
import unittest

from harness import APP_HOST, APP_ORIGIN, Answer, ask
from hosting import App, Person, until

# More than the places for strangers (`RequestLimits`), fewer than the connections of the app.
MANY = 270
TOKEN = "c5" * 32


class SlowClientsTest(unittest.TestCase):
    app: App

    @classmethod
    def setUpClass(cls) -> None:
        cls.app = App()
        cls.addClassCleanup(cls.app.close)

    def direct(self, path: str) -> Answer:
        """As the health check of the container asks, without Caddy."""
        host, _, port = self.app.environment["STUFFCLOUD_LISTEN"].partition(":")
        connection = http.client.HTTPConnection(host, int(port), timeout=10)
        try:
            connection.request("GET", path)
            reply = connection.getresponse()
            return Answer(reply.status, tuple(reply.getheaders()), reply.read())
        finally:
            connection.close()

    def metric(self, name: str) -> int:
        found = re.search(rf"^{re.escape(name)} (\d+)$", self.direct("/metrics").body.decode(), re.MULTILINE)
        return int(found[1]) if found else 0

    def hold(self, sent: bytes, count: int) -> None:
        for _ in range(count):
            connection = socket.create_connection(("127.0.0.1", self.app.stack.lan.port), timeout=10)
            self.addCleanup(connection.close)
            connection.sendall(sent)

    def assert_everybody_gets_in(self, person: Person) -> None:
        self.assertEqual(self.direct("/healthz").status, 200)
        person.expect(200, "GET", "/account")
        self.assertEqual(ask(self.app.stack.lan, APP_HOST, "/api/v1/features").status, 200)
        # Registers, which is what a stranger wants: a request with a body.
        Person(self.app, f"{person.login}-again")

    def test_half_heads_stay_with_the_proxy(self) -> None:
        person = Person(self.app, "heads")
        before = self.metric("stuffcloud_connections_open")
        self.hold(f"GET /api/v1/features HTTP/1.1\r\nHost: {APP_HOST}\r\nX-Half: ".encode(), MANY)
        self.assert_everybody_gets_in(person)
        self.assertLess(self.metric("stuffcloud_connections_open"), before + MANY // 2)

    def test_half_logins_keep_nobody_out(self) -> None:
        person = Person(self.app, "bodies")
        lines = [
            "POST /api/v1/auth/login HTTP/1.1", f"Host: {APP_HOST}", f"Origin: {APP_ORIGIN}", f"X-CSRF-Token: {TOKEN}",
            f"Cookie: __Host-stuffcloud-csrf={TOKEN}", "Content-Type: application/json", "Content-Length: 1000", "", '{"login":',
        ]
        self.hold("\r\n".join(lines).encode(), MANY)
        until("the places are taken", lambda: self.metric('stuffcloud_clients_turned_away_total{reason="place_needed"}') > 0, 20)
        self.assert_everybody_gets_in(person)


if __name__ == "__main__":
    unittest.main()
