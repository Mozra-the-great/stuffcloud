"""Sites with a password behind the real Caddy and the real `edge` (H-19 #104, ADR 0060).

    cargo build -p stuffcloud-edge
    STUFFCLOUD_CADDY=/path/to/caddy python3 -m unittest discover -s tests/serving

No `app` runs here: these tests write its file themselves, from the schema of `crates/edge-db`. With the real one:
test_site_passwords.py.
"""
from __future__ import annotations

import itertools
import threading
import unittest

from edge import COOKIE, HASHED, WORD, Edge, host, unlock
from harness import BASE, Answer, Listener, Stack, ask, header_set

PATHS = ("/", "/index.html", "/style.css", "/dir/", "/none", "/?a=b")


class EdgeTest(unittest.TestCase):
    edge: Edge
    stack: Stack

    @classmethod
    def setUpClass(cls) -> None:
        cls.edge = Edge()
        cls.edge.write({"open": True, "second": True, "home": False})
        cls.edge.start()
        cls.addClassCleanup(cls.edge.stop)
        cls.stack = Stack(edge_ports=(cls.edge.lan, cls.edge.tunnel))
        cls.addClassCleanup(cls.stack.close)
        for name in ("open", "second", "ghost"):
            cls.stack.site(name, "public-account-protected")
        cls.stack.site("home", "internal-account-protected")
        for name in ("open", "second", "home"):
            cls.stack.file(name, "style.css", b"body{}")
            cls.stack.file(name, "dir/index.html", b"<title>dir</title>")

    def unlock(self, listener: Listener, name: str, word: str = WORD, client: str = "192.0.2.1", **more: str) -> Answer:
        return unlock(listener, name, word, client, **more)

    def cookie(self, listener: Listener, name: str) -> str:
        answer = self.unlock(listener, name)
        self.assertEqual((answer.status, answer.get("Location")), (303, "/"))
        given = answer.get("Set-Cookie") or ""
        self.assertRegex(given, rf"^{COOKIE}=[0-9a-f]{{64}}; Path=/; Secure; HttpOnly; SameSite=Lax; Max-Age=43200$")
        return given.split(";")[0]

    def test_no_path_opens_without_the_password_and_every_one_does_with_it(self) -> None:
        for listener, name in ((self.stack.lan, "open"), (self.stack.lan, "home"), (self.stack.tunnel, "open")):
            cookie = self.cookie(listener, name)
            for path in PATHS:
                with self.subTest(name=name, path=path):
                    closed = ask(listener, host(name), path)
                    self.assertEqual(closed.status, 401)
                    self.assertEqual(closed.policy(), header_set("page-form"))
                    self.assertIn(b'action="/.stuffcloud/unlock"', closed.body)
                    opened = ask(listener, host(name), path, headers={"Cookie": cookie})
                    self.assertEqual(opened.status, 404 if path == "/none" else 200)
                    self.assertIsNone(opened.get("Set-Cookie"))

    def test_a_cookie_of_another_site_or_password_does_not_count(self) -> None:
        cookie = self.cookie(self.stack.tunnel, "open")
        planted = cookie.replace("__Host-", "")
        for name, given in (("second", cookie), ("open", f"{cookie}; {cookie}"), ("open", f"{cookie[:-1]}g"), ("open", planted)):
            self.assertEqual(ask(self.stack.tunnel, host(name), headers={"Cookie": given}).status, 401)
        self.addCleanup(self.edge.write, {"open": True, "second": True, "home": False})
        self.edge.write({"open": True}, b"w" * 16)
        self.assertEqual(ask(self.stack.tunnel, host("open"), headers={"Cookie": cookie}).status, 401)

    def test_one_network_does_not_keep_others_out(self) -> None:
        # The attack of the review of #520: 256 lines of one /48, more often than the site takes. A process of its own, because
        # what it remembers would slow the other tests down.
        edge = Edge()
        edge.write({"open": True})
        edge.start()
        self.addCleanup(edge.stop)
        stack = Stack(edge_ports=(edge.lan, edge.tunnel))
        self.addCleanup(stack.close)
        stack.site("open", "public-account-protected")
        done, count, guesses = threading.Event(), itertools.count(), []

        def guess() -> None:
            while not done.is_set():
                client = f"2001:db8:1:{(next(count) % 256) << 8:x}::1"
                guesses.append(self.unlock(stack.tunnel, "open", "wrong", client).status)

        attackers = [threading.Thread(target=guess) for _ in range(8)]
        for attacker in attackers:
            attacker.start()
        try:
            # What the site has for everybody was used up in the first moment.
            while guesses.count(429) < 30:
                done.wait(0.1)
            visitors = [f"{network}.{last}" for network in ("192.0.2", "198.51.100", "203.0.113") for last in (1, 2, 3, 4)]
            entered = []
            for visitor in [*visitors, "2001:db8:2::1", "2001:db8:3::1"]:
                entered.append(self.unlock(stack.tunnel, "open", client=visitor).status)
                done.wait(0.3)
        finally:
            done.set()
            for attacker in attackers:
                attacker.join()
        self.assertEqual(entered, [303] * 14)
        self.assertLessEqual(set(guesses), {403, 429})

    def test_what_is_not_in_the_file_is_unknown(self) -> None:
        # `ghost` still has its files and its route, and `home` is internal: from outside both look like nothing at all.
        for listener, name in ((self.stack.lan, "ghost"), (self.stack.tunnel, "ghost"), (self.stack.tunnel, "home")):
            for path in PATHS:
                with self.subTest(name=name, path=path):
                    never = ask(listener, host("never-was-one"), path)
                    self.assertEqual(never.status, 404)
                    found = ask(listener, host(name), path)
                    if name == "ghost":
                        # Caddy asks `edge` about it, and its `Vary` and the order of the headers tell so. That says only that
                        # there was a public site, for the moment that `app` needs for its two steps (ADR 0060).
                        self.assertEqual((found.status, found.policy(), found.body), (404, never.policy(), never.body))
                    else:
                        self.assertEqual(found.comparable(), never.comparable())
            self.assertEqual(self.unlock(listener, name).status, 404)
        # Without Caddy in between, too: the port alone says that this is the internet.
        direct = [ask(Listener(self.edge.tunnel), host(name), "/authorize") for name in ("home", "never-was-one")]
        self.assertEqual(direct[0].comparable(), direct[1].comparable())
        self.assertEqual(ask(Listener(self.edge.lan), host("home"), "/authorize").status, 401)

    def test_too_many_cookies_open_nothing(self) -> None:
        # Another site of the domain can plant them (ZT-02): an error for this visitor is accepted, a way in is not.
        cookie = self.cookie(self.stack.tunnel, "open")
        bomb = "; ".join([cookie, *(f"c{number}={'x' * 4_000}" for number in range(20))])
        answer = ask(self.stack.tunnel, host("open"), headers={"Cookie": bomb})
        self.assertEqual((answer.status, answer.get("Set-Cookie")), (431, None))

    def test_a_form_of_another_origin_is_refused(self) -> None:
        for more in (
            {"Origin": f"https://{host('second')}"}, {"Origin": "null"}, {"Origin": f"http://{host('open')}"},
            {"Sec_Fetch_Site": "same-site"},
        ):
            with self.subTest(more=more):
                answer = self.unlock(self.stack.tunnel, "open", **more)
                self.assertEqual((answer.status, answer.get("Set-Cookie")), (403, None))
                self.assertEqual(answer.policy(), header_set("page"))

    def test_guessing_gets_slow_for_one_client_only(self) -> None:
        guesses = [self.unlock(self.stack.tunnel, "second", "wrong", "192.0.2.7") for _ in range(8)]
        self.assertEqual([answer.status for answer in guesses[:6]], [403] * 6)
        self.assertIn(429, [answer.status for answer in guesses[6:]])
        for answer in guesses:
            self.assertEqual(answer.policy(), header_set("page-form"))
        self.assertEqual(self.unlock(self.stack.tunnel, "second", client="192.0.2.8").status, 303)

    def test_nobody_gets_in_without_the_file_and_the_log_names_nobody(self) -> None:
        cookie = self.cookie(self.stack.tunnel, "open")
        (self.edge.directory / "edge.sqlite3").unlink()
        try:
            for name in ("open", "ghost"):
                answer = ask(self.stack.tunnel, host(name), headers={"Cookie": cookie})
                self.assertEqual((answer.status, answer.policy()), (503, header_set("page")))
        finally:
            self.edge.write({"open": True, "second": True, "home": False})
        self.assertEqual(ask(self.stack.tunnel, host("open"), headers={"Cookie": cookie}).status, 200)
        said = self.edge.said()
        self.assertIn('"request":"authorize"', said)
        for secret in (BASE, cookie.split("=")[1], WORD, "192.0.2.", "127.0.0.2", HASHED):
            self.assertNotIn(secret, said)


if __name__ == "__main__":
    unittest.main()
