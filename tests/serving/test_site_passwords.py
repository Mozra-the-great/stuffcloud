"""The password of a site with the real app, the real `edge` and the real Caddy (#53, ADR 0063).

    cargo build -p stuffcloud-app -p stuffcloud-edge
    STUFFCLOUD_CADDY=/path/to/caddy python3 -m unittest discover -s tests/serving

A failure at every step of a pass is in crates/app/src/protected_sites_tests.rs. Here is what a visitor gets.
"""
from __future__ import annotations

import contextlib
import os
import stat
import threading
import unittest

from edge import COOKIE, GROUP, Edge, host, unlock
from harness import BASE, Answer, Listener, ask
from hosting import App, Person

PAGE = b"<!doctype html><title>the page behind a password</title>"
FIRST, SECOND = "tomatoes in may", "tomatoes in june"


class SitePasswordTest(unittest.TestCase):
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

    def path(self, name: str) -> str:
        return f"/sites/{BASE}/{name}/password"

    def set(self, name: str, word: str) -> None:
        done = self.person.expect(200, "PUT", self.path(name), {"password": word})
        self.assertTrue(done["resource"]["meta"]["has_password"])

    def visit(self, name: str, cookie: str = "", listener: Listener | None = None) -> Answer:
        return ask(listener or self.app.stack.tunnel, host(name), headers={"Cookie": cookie} if cookie else {})

    def enter(self, name: str, word: str) -> str:
        answer = unlock(self.app.stack.tunnel, name, word)
        self.assertEqual(answer.status, 303, answer.body)
        cookie = (answer.get("Set-Cookie") or "").split(";")[0]
        self.assertTrue(cookie.startswith(f"{COOKIE}="))
        return cookie

    def assert_asks(self, name: str, cookie: str = "") -> None:
        for listener in (self.app.stack.lan, self.app.stack.tunnel):
            answer = self.visit(name, cookie, listener)
            self.assertEqual(answer.status, 401)
            self.assertNotIn(PAGE, answer.body)

    def assert_open(self, name: str, cookie: str = "") -> None:
        answer = self.visit(name, cookie)
        self.assertEqual((answer.status, answer.body), (200, PAGE))

    def test_from_the_first_password_to_the_last(self) -> None:
        self.person.publish("walk", PAGE)
        self.assert_open("walk")
        self.set("walk", FIRST)
        self.assert_asks("walk")
        self.assertEqual(unlock(self.app.stack.tunnel, "walk", SECOND).status, 403)
        cookie = self.enter("walk", FIRST)
        self.assert_open("walk", cookie)

        # Another one, and the same again: whoever was in has to give it again.
        self.set("walk", SECOND)
        self.assert_asks("walk", cookie)
        self.assertEqual(unlock(self.app.stack.tunnel, "walk", FIRST, client="192.0.2.2").status, 403)
        cookie = self.enter("walk", SECOND)
        self.set("walk", SECOND)
        self.assert_asks("walk", cookie)
        cookie = self.enter("walk", SECOND)

        # Offline it is unknown, and it still asks when it is back.
        self.person.expect(200, "POST", f"/sites/{BASE}/walk/take-down")
        never = self.visit("never-was-one")
        self.assertEqual(self.visit("walk", cookie).comparable(), never.comparable())
        self.person.expect(200, "POST", f"/sites/{BASE}/walk/put-up")
        self.assert_asks("walk")
        self.assert_open("walk", cookie)

        self.app.host("site", "replace-keys")
        self.assert_asks("walk", cookie)

        self.person.expect(200, "DELETE", self.path("walk"))
        self.assert_open("walk")

    def test_the_group_of_edge_can_read_its_file_and_nothing_else(self) -> None:
        self.assertNotEqual(GROUP, os.getgid(), "whoever runs this test has to be in a second group")
        self.person.publish("rights", PAGE)
        self.set("rights", FIRST)
        file = self.edge.directory / "edge.sqlite3"
        found = file.stat()
        self.assertEqual((found.st_gid, stat.S_IMODE(found.st_mode)), (GROUP, 0o640))
        self.assertEqual([path.name for path in self.edge.directory.iterdir()], [file.name])
        for directory in self.app.directories:
            # The marks and the reports are what `edge` writes itself (ADR 0074, ADR 0082).
            if directory in (self.edge.directory, self.edge.marks, self.edge.reports):
                continue
            files = 0
            for path in directory.rglob("*"):
                found = path.stat()
                self.assertNotEqual(found.st_gid, GROUP, path)
                if path.is_file():
                    files += 1
                    self.assertEqual(stat.S_IMODE(found.st_mode) & stat.S_IRWXO, 0, path)
            self.assertGreater(files, 0, directory)

    def test_a_site_with_a_password_is_closed_from_its_first_moment(self) -> None:
        self.person.expect(201, "PUT", f"/sites/{BASE}/early", {"visibility": "public"})
        self.set("early", FIRST)
        version = self.person.upload("early", PAGE)
        seen: list[int] = []
        done = threading.Event()

        def look() -> None:
            while not done.is_set():
                seen.append(self.visit("early").status)

        visitor = threading.Thread(target=look)
        visitor.start()
        try:
            self.person.expect(200, "POST", f"{version}/publish", {"lifetime": "1h"})
            self.assert_asks("early")
        finally:
            done.set()
            visitor.join()
        # Unknown, for the moment that Caddy asks already or not yet, and then the form.
        self.assertLessEqual(set(seen), {404, 401})
        self.assert_open("early", self.enter("early", FIRST))

    def test_while_a_password_changes_the_old_one_or_none_counts(self) -> None:
        self.person.publish("busy", PAGE)
        self.set("busy", FIRST)
        cookie = self.enter("busy", FIRST)
        for word in (SECOND, FIRST, SECOND):
            self.set("busy", word)
            self.assert_asks("busy", cookie)
            self.assert_asks("busy")
        self.assert_open("busy", self.enter("busy", SECOND))

    def test_a_crash_and_a_restart_open_nothing(self) -> None:
        self.person.publish("crash", PAGE)
        self.set("crash", FIRST)
        cookie = self.enter("crash", FIRST)
        self.app.kill()
        try:
            # Without `app` everything goes on.
            self.assert_asks("crash")
            self.assert_open("crash", cookie)
            # A password from the host counts at once.
            self.app.host("site", "set-password", str(self.number("crash")), document={"password": SECOND})
            self.assert_asks("crash", cookie)
            cookie = self.enter("crash", SECOND)
            # The file is lost: closed until `app` makes it again, with other keys.
            (self.edge.directory / "edge.sqlite3").unlink()
            self.assertEqual(self.visit("crash", cookie).status, 503)
        finally:
            self.app.start()
        self.assert_asks("crash", cookie)
        self.assert_open("crash", self.enter("crash", SECOND))

    def number(self, name: str) -> int:
        """The number of a site, as the operator sees it."""
        sites = self.app.host("site", "list", "--limit", "200")["sites"]
        return next(site["meta"]["id"] for site in sites if site["meta"]["name"] == name)

    def test_without_edge_nobody_gets_in(self) -> None:
        self.person.publish("alone", PAGE)
        self.set("alone", FIRST)
        cookie = self.enter("alone", FIRST)
        self.edge.stop()
        try:
            for given in ("", cookie):
                answer = self.visit("alone", given)
                self.assertEqual(answer.status, 502)
                self.assertNotIn(PAGE, answer.body)
        finally:
            self.edge.start()
        self.assert_open("alone", cookie)

    @unittest.skipIf(os.name == "nt", "rights of files are those of Unix")
    def test_the_file_is_for_app_and_its_group_only(self) -> None:
        file = self.edge.directory / "edge.sqlite3"
        self.assertEqual(stat.S_IMODE(file.stat().st_mode), 0o640)
        with contextlib.suppress(FileNotFoundError):
            self.fail(f"left behind: {(self.edge.directory / 'edge.sqlite3.new').stat()}")


if __name__ == "__main__":
    unittest.main()
