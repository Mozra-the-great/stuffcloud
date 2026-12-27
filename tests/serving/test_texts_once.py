"""Texts that can be read once, with the real app, the real `edge` and the real Caddy (#53, ADR 0074).

    cargo build -p stuffcloud-app -p stuffcloud-edge
    STUFFCLOUD_CADDY=/path/to/caddy python3 -m unittest discover -s tests/serving

A failure at every step of a pass is in crates/app/src/text_reads_tests.rs. Here is what visitors get.
"""
from __future__ import annotations

import os
import shutil
import stat
import threading
import unittest
from typing import Any

from edge import Edge, host, unlock, view
from harness import BASE, Answer, Listener, ask, header_set
from hosting import GONE, App, Person, until

WORD = "tomatoes in may"
# `EVERY` of the pass of the app that follows `edge`, and more for a slow machine.
SOON = 30.0


class TextOnceTest(unittest.TestCase):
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

    def secret(self, name: str) -> bytes:
        return f"the secret of {name}".encode()

    def put(self, name: str, once: bool = True, more: str = "") -> Any:
        text = {
            "title": f"About {name}", "pictures": False, "once": once,
            "files": [{"name": "notes.txt", "language": None, "content": self.secret(name).decode() + more}],
        }
        answer = self.person.call("PUT", f"/sites/{BASE}/{name}/text", text)
        self.assertIn(answer.status, (200, 201), answer.body)

    def publish(self, name: str, visibility: str = "public") -> None:
        self.person.expect(201, "PUT", f"/sites/{BASE}/{name}", {"visibility": visibility})
        self.put(name)

    def visit(self, name: str, target: str = "/", method: str = "GET", listener: Listener | None = None, cookie: str = "") -> Answer:
        return ask(listener or self.app.stack.tunnel, host(name), target, method, {"Cookie": cookie} if cookie else {})

    def view(self, name: str, listener: Listener | None = None, **more: str) -> Answer:
        return view(listener or self.app.stack.tunnel, name, **more)

    def read_at(self, name: str) -> str | None:
        return self.person.expect(200, "GET", f"/sites/{BASE}/{name}/text")["meta"].get("read_at")

    def assert_asks(self, name: str) -> None:
        answer = self.visit(name)
        self.assertEqual((answer.status, answer.policy()), (200, header_set("page-form")))
        self.assertIn(b"/.stuffcloud/view", answer.body)
        self.assertNotIn(b"secret", answer.body)
        self.assertNotIn(b"About", answer.body)

    def assert_read(self, name: str) -> None:
        for answer in (self.visit(name), self.view(name)):
            self.assertEqual(answer.status, 410, answer.body)
            self.assertNotIn(b"secret", answer.body)

    def test_seen_once_and_then_gone(self) -> None:
        self.publish("walk")
        files = [path.relative_to(self.app.stack.files / BASE / "walk").as_posix() for path in self.app.files_with(self.secret("walk"))]
        self.assertEqual(len(files), 2)
        # Programs that make previews look, as often as they like, and find no path either.
        for method in ("GET", "HEAD"):
            for target in ("/", "/index.html", "/raw/notes.txt.txt", *(f"/{file}" for file in files)):
                answer = self.visit("walk", target, method)
                self.assertEqual(answer.status, 200 if target == "/" else 404)
                self.assertNotIn(b"secret", answer.body)
        self.assert_asks("walk")
        answer = self.view("walk")
        self.assertEqual(answer.status, 200)
        self.assertIn(self.secret("walk"), answer.body)
        self.assertEqual(answer.policy(), header_set("site-text", "tunnel", protected=True))
        self.assert_read("walk")
        for file in files:
            self.assertEqual(self.visit("walk", f"/{file}").status, 404)
        self.assertIsNotNone(self.read_at("walk"))
        until("the list of sites knows it too", lambda: "read_at" in self.person.expect(200, "GET", f"/sites/{BASE}/walk")["meta"]["text"], SOON)
        until("the content is gone from the disk", lambda: not self.app.files_with(self.secret("walk")), GONE + SOON)
        self.assert_read("walk")
        # The next text of the same site is a new one.
        self.put("walk")
        self.assert_asks("walk")
        self.assertIn(self.secret("walk"), self.view("walk").body)

    def test_of_many_at_the_same_moment_one_gets_it(self) -> None:
        for turn in range(5):
            name = f"race-{turn}"
            self.publish(name)
            start, answers = threading.Barrier(16), []

            def read(number: int, name: str = name, start: threading.Barrier = start, answers: list[Answer] = answers) -> None:
                listener = self.app.stack.lan if number % 2 else self.app.stack.tunnel
                start.wait()
                answers.append(self.view(name, listener, client=f"192.0.2.{number + 1}"))

            readers = [threading.Thread(target=read, args=(number,)) for number in range(16)]
            for reader in readers:
                reader.start()
            for reader in readers:
                reader.join()
            seen = [answer for answer in answers if self.secret(name) in answer.body]
            self.assertEqual([answer.status for answer in seen], [200])
            self.assertLessEqual({answer.status for answer in answers} - {200}, {410, 429})
            self.assertEqual(len([answer for answer in answers if answer.status == 200]), 1)
            self.assert_read(name)

    def test_it_works_while_the_app_is_stopped_and_after_a_crash(self) -> None:
        self.publish("alone")
        self.publish("unread")
        self.app.kill()
        try:
            self.assert_asks("alone")
            self.assertIn(self.secret("alone"), self.view("alone").body)
            self.assert_read("alone")
            # `edge` forgets nothing with a restart.
            self.edge.stop()
            self.edge.start()
            self.assert_read("alone")
        finally:
            self.app.start()
        self.assert_read("alone")
        self.assertIsNotNone(self.read_at("alone"))
        self.assertIsNone(self.read_at("unread"))
        until("no mark is left", lambda: not list(self.edge.marks.iterdir()), SOON)
        self.assert_read("alone")
        self.assert_asks("unread")

    def test_first_the_password_and_then_the_question(self) -> None:
        self.publish("both")
        self.person.expect(200, "PUT", f"/sites/{BASE}/both/password", {"password": WORD})
        for answer in (self.visit("both"), self.view("both")):
            self.assertEqual(answer.status, 401)
            self.assertNotIn(b"secret", answer.body)
            self.assertNotIn(b"/.stuffcloud/view", answer.body)
        entered = unlock(self.app.stack.tunnel, "both", WORD)
        self.assertEqual(entered.status, 303)
        cookie = (entered.get("Set-Cookie") or "").split(";")[0]
        self.assertIn(b"/.stuffcloud/view", self.visit("both", cookie=cookie).body)
        self.assertIn(self.secret("both"), self.view("both", Cookie=cookie).body)
        self.assertEqual(self.view("both", Cookie=cookie).status, 410)
        # Whoever does not know the password is not told that it was read.
        self.assertEqual(self.visit("both").status, 401)

    def test_a_new_text_and_the_setting(self) -> None:
        self.publish("change")
        self.put("change", more=" and more")
        answer = self.view("change")
        self.assertIn(b" and more", answer.body)
        self.assert_read("change")
        self.put("change", once=False)
        for _look in range(2):
            self.assertIn(self.secret("change"), self.visit("change").body)
        self.assertEqual(self.visit("change", "/raw/notes.txt.txt").body, self.secret("change"))
        self.assertEqual(self.view("change").status, 404)
        self.put("change")
        self.assert_asks("change")
        self.assertEqual(self.visit("change", "/raw/notes.txt.txt").status, 404)
        # Offline it is unknown, also to whoever still has the page that asks.
        self.person.expect(200, "POST", f"/sites/{BASE}/change/take-down")
        never = self.visit("never-was-one")
        self.assertEqual(self.visit("change").comparable(), never.comparable())
        self.assertEqual(self.view("change").status, 404)
        self.person.expect(200, "POST", f"/sites/{BASE}/change/put-up")
        self.assert_asks("change")
        self.assertIn(self.secret("change"), self.view("change").body)

    def test_the_internet_learns_nothing_of_an_internal_text(self) -> None:
        self.publish("home", "internal")
        tunnel = self.app.stack.tunnel
        self.assertEqual(self.visit("home").comparable(), self.visit("never-was-one").comparable())
        self.assertEqual(self.view("home", tunnel).comparable(), self.view("never-was-one", tunnel).comparable())
        self.assertIsNone(self.read_at("home"))
        self.assertIn(self.secret("home"), self.view("home", self.app.stack.lan).body)

    def test_what_is_no_consent_uses_nothing_up(self) -> None:
        self.publish("careful")
        cases = (
            ({"Origin": "https://example.net"}, 403), ({"Origin": f"https://{host('walk')}"}, 403), ({"Sec_Fetch_Site": "cross-site"}, 403),
            ({"body": b""}, 400), ({"body": b"read=twice"}, 400), ({"body": b"read=once&read=once"}, 400),
        )
        for more, status in cases:
            with self.subTest(more=more):
                self.assertEqual(self.view("careful", **more).status, status)  # type: ignore[arg-type]
        for method in ("GET", "HEAD", "PUT", "DELETE", "OPTIONS"):
            self.assertIn(self.visit("careful", "/.stuffcloud/view", method).status, (404, 405))
        self.assertIn(self.secret("careful"), self.view("careful").body)

    @unittest.skipIf(os.name == "nt" or os.getuid() == 0, "rights of files are those of Unix")
    def test_where_nothing_can_be_noted_nothing_is_shown(self) -> None:
        self.publish("full")
        # As on a full disk: `edge` can make no file.
        self.edge.marks.chmod(0o500)
        try:
            answer = self.view("full")
            self.assertEqual((answer.status, answer.policy()), (503, header_set("page")))
            self.assertNotIn(b"secret", answer.body)
        finally:
            self.edge.marks.chmod(0o770)
        self.assert_asks("full")
        self.assertIn(self.secret("full"), self.view("full").body)

    @unittest.skipIf(os.name == "nt", "rights of files are those of Unix")
    def test_a_mark_says_nothing_to_others(self) -> None:
        self.publish("mark")
        self.app.kill()
        try:
            self.assertEqual(self.view("mark").status, 200)
            [mark] = self.edge.marks.iterdir()
            status = mark.stat()
            self.assertEqual((stat.S_IMODE(status.st_mode), status.st_size), (0o600, 0))
            self.assertRegex(mark.name, r"\A[0-9a-f]{32}\Z")
        finally:
            self.app.start()

    def test_the_log_names_nobody(self) -> None:
        self.publish("quiet")
        self.assertEqual(self.view("quiet", client="203.0.113.77").status, 200)
        said = self.edge.said()
        self.assertIn('"request":"view"', said)
        for word in (BASE, "203.0.113.77", "secret"):
            self.assertNotIn(word, said)


class RestoreTest(unittest.TestCase):
    """The server is put back to an older state (docs/EDGE.md)."""

    def assert_locked(self, app: App, name: str, cookie: str = "") -> None:
        """The page for a text of which nobody knows whether somebody has read it, to everybody who looks or confirms."""
        headers = {"Cookie": cookie} if cookie else {}
        for listener in (app.stack.tunnel, app.stack.lan):
            for answer in (ask(listener, host(name), "/", "GET", headers), view(listener, name, **headers)):
                self.assertEqual((answer.status, answer.policy()), (423, header_set("page")), name)
                self.assertIn(b"This text is locked at the moment", answer.body)
                self.assertIn("Dieser Text ist gerade gesperrt".encode(), answer.body)
                self.assertNotIn(b"opened", answer.body)
                self.assertNotIn(b"the old secret", answer.body)
                self.assertIn("no-store", answer.get("Cache-Control") or "")
            self.assertEqual(ask(listener, host(name), "/", "HEAD", headers).status, 423)

    def test_an_older_database_shows_nothing_twice(self) -> None:
        edge = Edge()
        app = App(edge)
        self.addCleanup(app.close)
        edge.start()
        self.addCleanup(edge.stop)
        person = Person(app, "alice")
        text = {"title": "", "pictures": False, "once": True, "files": [{"name": "a.txt", "language": None, "content": "the old secret"}]}
        for name in ("one", "two"):
            person.expect(201, "PUT", f"/sites/{BASE}/{name}", {"visibility": "public"})
            person.expect(201, "PUT", f"/sites/{BASE}/{name}/text", text)
        app.stop()
        copy = app.stack.root / "copy"
        shutil.copytree(app.data, copy)
        app.start()
        self.assertIn(b"the old secret", view(app.stack.tunnel, "one").body)
        until("the app has followed", lambda: not list(edge.marks.iterdir()), SOON)
        app.stop()
        shutil.rmtree(app.data)
        shutil.copytree(copy, app.data)
        app.start()
        for name in ("one", "two"):
            self.assert_locked(app, name)
            meta = person.expect(200, "GET", f"/sites/{BASE}/{name}")["meta"]["text"]
            self.assertEqual(meta["read_state"], "unknown", name)
        # With a password nobody learns that before they gave it, and from the internet an internal one is unknown.
        person.expect(200, "PUT", f"/sites/{BASE}/one/password", {"password": WORD})
        for answer in (ask(app.stack.tunnel, host("one"), "/"), view(app.stack.tunnel, "one")):
            self.assertEqual(answer.status, 401)
            self.assertNotIn(b"locked", answer.body)
        cookie = (unlock(app.stack.tunnel, "one", WORD).get("Set-Cookie") or "").split(";")[0]
        self.assert_locked(app, "one", cookie)
        person.expect(200, "DELETE", f"/sites/{BASE}/one/password")
        person.expect(200, "PUT", f"/sites/{BASE}/one", {"visibility": "internal"})
        unknown = ask(app.stack.tunnel, host("never-was-one"), "/")
        self.assertEqual(ask(app.stack.tunnel, host("one"), "/").comparable(), unknown.comparable())
        self.assertEqual(ask(app.stack.lan, host("one"), "/").status, 423)
        person.expect(200, "PUT", f"/sites/{BASE}/one", {"visibility": "public"})
        self.assertEqual(list(edge.marks.iterdir()), [])
        log = (app.stack.root / "app.log").read_text(encoding="utf-8")
        self.assertIn("settle-texts", log)
        self.assertEqual(app.host("site", "settle-texts", "read"), {"dry_run": False, "texts": 2})
        for name in ("one", "two"):
            self.assertEqual(view(app.stack.tunnel, name).status, 410, name)
            meta = person.expect(200, "GET", f"/sites/{BASE}/{name}")["meta"]["text"]
            self.assertEqual(meta["read_state"], "presumed_read", name)

        # A lost file of `edge` looks the same, and the operator knows better.
        person.expect(200, "PUT", f"/sites/{BASE}/two/text", text)
        app.stop()
        (edge.directory / "edge.sqlite3").unlink()
        app.start()
        self.assert_locked(app, "two")
        self.assertEqual(app.host("site", "settle-texts", "unread"), {"dry_run": False, "texts": 1})
        asked = ask(app.stack.tunnel, host("two"), "/")
        self.assertEqual((asked.status, asked.policy()), (200, header_set("page-form")))
        self.assertIn(b"the old secret", view(app.stack.tunnel, "two").body)
        self.assertEqual(view(app.stack.tunnel, "two").status, 410)

        # Everything of the server at once cannot be noticed: the operator says it.
        person.expect(200, "PUT", f"/sites/{BASE}/one/text", text)
        self.assertEqual(app.host("site", "settle-texts", "read", "--dry-run"), {"dry_run": True, "texts": 1})
        self.assertEqual(app.host("site", "settle-texts", "read"), {"dry_run": False, "texts": 1})
        self.assertEqual(view(app.stack.tunnel, "one").status, 410)


if __name__ == "__main__":
    unittest.main()
