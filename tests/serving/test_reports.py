"""Reports about sites, with the real app, the real `edge` and the real Caddy (#55, ADR 0082).

    cargo build -p stuffcloud-app -p stuffcloud-edge
    STUFFCLOUD_CADDY=/path/to/caddy python3 -m unittest discover -s tests/serving

The paces are tested in crates/edge/src/report_limits.rs. Here is what visitors get, and what reaches the moderators.
"""
from __future__ import annotations

import unittest
import urllib.parse
from typing import Any

from edge import Edge, host, report
from harness import BASE, Answer, Listener, ask, header_set
from hosting import App, Person, until

PATH = "/.stuffcloud/report"
# `TAKE_EVERY` of the app, and more for a slow machine.
SOON = 30.0


def form(reason: str, note: str) -> bytes:
    return urllib.parse.urlencode({"reason": reason, "note": note}).encode()


class ReportsTest(unittest.TestCase):
    app: App
    edge: Edge

    @classmethod
    def setUpClass(cls) -> None:
        cls.edge = Edge()
        cls.app = App(cls.edge)
        cls.addClassCleanup(cls.app.close)
        cls.edge.start()
        cls.addClassCleanup(cls.edge.stop)
        cls.person = Person(cls.app, "alice")

    def publish(self, name: str, visibility: str = "public") -> bytes:
        page = f"<title>the page of {name}</title>".encode()
        self.person.publish(name, page, visibility)
        return page

    def look(self, name: str, listener: Listener | None = None, target: str = PATH, method: str = "GET") -> Answer:
        return ask(listener or self.app.stack.tunnel, host(name), target, method)

    def case(self, name: str, state: str = "open") -> dict[str, Any] | None:
        listed = self.app.host("report", "list", "--state", state, "--limit", "200")
        self.assertEqual(listed["intake"], "on")
        return next((case for case in listed["cases"] if case["address"] == host(name)), None)

    def count(self, name: str) -> int:
        case = self.case(name)
        return case["count"] if case else 0

    def test_from_the_visitor_to_the_block_and_back(self) -> None:
        page = self.publish("walk")
        asked = self.look("walk")
        self.assertEqual((asked.status, asked.policy()), (200, header_set("page-form")))
        self.assertIn(b'<form method="post" action="/.stuffcloud/report">', asked.body)
        note = "It is <script>alert(1)</script>\r\nand \u202e asks"
        sent = report(self.app.stack.tunnel, "walk", form("phishing", note))
        self.assertEqual(sent.status, 200, sent.body)
        self.assertNotIn(b"alert", sent.body)
        until("the moderators have it", lambda: self.count("walk") == 1, SOON)
        case = self.case("walk")
        assert case is not None
        whole = self.app.host("report", "get", str(case["id"]))
        self.assertEqual(whole["reports"][0]["reason"], "phishing")
        self.assertEqual(whole["reports"][0]["note"], "It is <script>alert(1)</script>\nand \ufffd asks")
        self.assertEqual(whole["site"]["owner"], "alice")
        until("no file is left", lambda: not list(self.edge.reports.iterdir()), SOON)

        self.assertEqual(self.look("walk", target="/").body, page)
        self.app.host("report", "handle", str(case["id"]), document={"take_down": True, "note": "seen"})
        never = self.look("never-was-one", target="/")
        for listener in (self.app.stack.tunnel, self.app.stack.lan):
            self.assertEqual(self.look("walk", listener, "/").status, 404)
        self.assertEqual(self.look("walk", target="/").comparable(), never.comparable())
        # Its owner gets it online with nothing.
        self.person.expect(200, "POST", f"/sites/{BASE}/walk/take-down")
        self.person.expect(200, "POST", f"/sites/{BASE}/walk/put-up")
        self.person.expect(200, "POST", f"{self.person.upload('walk', b'another')}/publish", {"lifetime": "1h"})
        self.assertEqual(self.look("walk", target="/").status, 404)
        meta = self.person.expect(200, "GET", f"/sites/{BASE}/walk")["meta"]
        self.assertIn("blocked_since", meta)
        self.app.host("site-block", "remove", str(meta["id"]))
        self.assertEqual(self.look("walk", target="/").body, b"another")

    def test_nothing_is_lost_while_the_app_is_stopped(self) -> None:
        self.publish("alone")
        self.app.kill()
        try:
            for number in range(2):
                sent = report(self.app.stack.tunnel, "alone", form("malware", str(number)), client=f"198.51.100.{number}")
                self.assertEqual(sent.status, 200)
            self.edge.stop()
            self.edge.start()
            self.assertEqual(report(self.app.stack.tunnel, "alone", client="198.51.100.9").status, 200)
            self.assertEqual(len(list(self.edge.reports.iterdir())), 3)
        finally:
            self.app.start()
        until("all three are there", lambda: self.count("alone") == 3, SOON)
        until("no file is left", lambda: not list(self.edge.reports.iterdir()), SOON)
        self.assertEqual(self.count("alone"), 3)

    def test_the_answer_tells_nothing_about_the_site(self) -> None:
        self.publish("locked")
        self.person.expect(200, "PUT", f"/sites/{BASE}/locked/password", {"password": "tomatoes in may"})
        self.publish("home", "internal")
        self.publish("open")
        tunnel = self.app.stack.tunnel
        # With or without a password: the form and the answer are the same.
        self.assertEqual(self.look("locked").comparable(), self.look("open").comparable())
        for name in ("locked", "open"):
            self.assertEqual(report(tunnel, name, client="203.0.113.1").status, 200)
        # To the internet an internal site is none, also here.
        self.assertEqual(self.look("home").comparable(), self.look("never-was-one").comparable())
        self.assertEqual(report(tunnel, "home").comparable(), report(tunnel, "never-was-one").comparable())
        self.assertEqual(report(tunnel, "home").status, 404)
        self.assertEqual(self.look("home", self.app.stack.lan).status, 200)
        until("both are there", lambda: self.count("locked") == 1 and self.count("open") == 1, SOON)
        self.assertEqual(self.count("home"), 0)

    def test_what_is_no_report(self) -> None:
        self.publish("careful")
        tunnel = self.app.stack.tunnel
        cases: tuple[tuple[dict[str, Any], int], ...] = (
            ({"Origin": "https://example.net"}, 403), ({"Sec_Fetch_Site": "cross-site"}, 403), ({"Content_Type": "text/plain"}, 400),
            ({"body": b""}, 400), ({"body": b"reason=spam&note="}, 400), ({"body": b"reason=other&reason=other"}, 400),
            ({"body": form("other", "a" * 9_100)}, 413),
        )
        for more, status in cases:
            with self.subTest(more=str(more)[:60]):
                self.assertEqual(report(tunnel, "careful", **more).status, status)
        self.assertEqual(self.look("careful", method="PUT").status, 404)

    def test_who_reports_too_often_has_to_wait(self) -> None:
        self.publish("busy")
        tunnel = self.app.stack.tunnel
        answers = [report(tunnel, "busy", client="203.0.113.7") for _ in range(3)]
        self.assertEqual([answer.status for answer in answers], [200, 200, 429])
        self.assertIsNotNone(answers[2].get("Retry-After"))
        self.assertEqual(report(tunnel, "busy", client="203.0.113.8").status, 200)
        until("the others are there", lambda: self.count("busy") == 3, SOON)

    def test_the_log_has_no_word_of_it(self) -> None:
        self.publish("quiet")
        self.assertEqual(report(self.app.stack.tunnel, "quiet", form("rights", "a word of its own"), client="203.0.113.20").status, 200)
        until("it is there", lambda: self.count("quiet") == 1, SOON)
        said = self.edge.said() + (self.app.stack.root / "app.log").read_text(encoding="utf-8", errors="replace")
        for word in ("a word of its own", "203.0.113.20"):
            self.assertNotIn(word, said)


if __name__ == "__main__":
    unittest.main()
