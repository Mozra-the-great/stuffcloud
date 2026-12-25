"""The life of a site with the real app and the real Caddy on the same directories (#49, ADR 0056, ADR 0057, ADR 0058).

    cargo build -p stuffcloud-app
    STUFFCLOUD_CADDY=/path/to/caddy python3 -m unittest discover -s tests/serving

The tests of the crates have a store that fails and a clock that jumps. Here is what they cannot see: that a visitor gets
the page, and that nothing is left of it afterwards.
"""
from __future__ import annotations

import io
import json
import unittest
import zipfile

from harness import APP_HOST, BASE, Answer, ask
from hosting import GONE, SLACK, TICK, App, Person, until

PAGE = b"<!doctype html><title>the page of a person</title>"
NEXT = b"<!doctype html><title>the next page of a person</title>"


class HostingTest(unittest.TestCase):
    app: App

    @classmethod
    def setUpClass(cls) -> None:
        cls.app = App()
        cls.addClassCleanup(cls.app.close)

    def visit(self, name: str) -> tuple[Answer, Answer]:
        """What somebody in the LAN and somebody from outside get."""
        host = f"{name}.{BASE}"
        return ask(self.app.stack.lan, host), ask(self.app.stack.visitors, host)

    def assert_online(self, name: str, page: bytes = PAGE) -> None:
        for answer in self.visit(name):
            self.assertEqual((answer.status, answer.body), (200, page))

    def is_unknown(self, name: str) -> bool:
        """Whether the address answers in every byte like one that never had a site."""
        found, never = self.visit(name), self.visit("never-was-one")
        self.assertEqual([answer.status for answer in never], [404, 404])
        return [answer.comparable() for answer in found] == [answer.comparable() for answer in never]

    def test_from_the_first_file_to_the_deletion_of_the_site(self) -> None:
        person = Person(self.app, "alice")
        person.expect(201, "PUT", f"/sites/{BASE}/walk", {"visibility": "public"})
        version = person.upload("walk", PAGE)
        self.assertTrue(self.is_unknown("walk"), "a version that is not published")
        person.expect(200, "POST", f"{version}/publish", {"lifetime": "1h"})
        self.assert_online("walk")

        person.expect(200, "POST", f"/sites/{BASE}/walk/take-down")
        self.assertTrue(self.is_unknown("walk"), "taken offline")
        person.expect(200, "POST", f"/sites/{BASE}/walk/put-up")
        self.assert_online("walk")

        self.app.end_now("walk")
        until("a site that ended is offline", lambda: self.is_unknown("walk"), TICK + SLACK)
        self.assertEqual(person.expect(200, "GET", f"/sites/{BASE}/walk")["meta"]["state"], "expired")

        person.expect(200, "DELETE", f"/sites/{BASE}/walk")
        self.assertTrue(self.is_unknown("walk"), "deleted")
        until("the files are deleted", lambda: not self.app.files_with(PAGE), GONE)
        person.delete_account()

    def test_the_copy_of_an_account_is_an_archive_that_others_can_read(self) -> None:
        person = Person(self.app, "carol")
        person.publish("carols", PAGE)
        person.upload("carols", NEXT)
        answer = person.call("POST", "/account/export?files=true")
        self.assertEqual((answer.status, answer.get("content-type")), (200, "application/zip"))
        with zipfile.ZipFile(io.BytesIO(answer.body)) as archive:
            self.assertIsNone(archive.testzip())
            folder = f"sites/carols.{BASE}"
            self.assertEqual(archive.namelist(), [f"{folder}/published/index.html", f"{folder}/draft/index.html", "account.json"])
            self.assertEqual(archive.read(f"{folder}/published/index.html"), PAGE)
            self.assertEqual(archive.read(f"{folder}/draft/index.html"), NEXT)
            document = json.loads(archive.read("account.json"))
        self.assertTrue(document["site_files"]["complete"])
        self.assertEqual(document["profile"]["login"], "carol")
        # Without its last byte this one cannot be opened.
        with self.assertRaises(zipfile.BadZipFile):
            zipfile.ZipFile(io.BytesIO(answer.body[:-1]))
        person.delete_account()

    def test_the_deletion_of_the_account_leaves_nothing(self) -> None:
        person = Person(self.app, "dave")
        other = Person(self.app, "erin")
        person.publish("daves", b"dave: " + PAGE)
        person.upload("daves", b"dave: " + NEXT)
        other.publish("erins", PAGE)
        self.assertEqual(len(self.app.files_with(b"dave: ")), 2)
        person.delete_account()
        self.assertTrue(self.is_unknown("daves"))
        self.assert_online("erins")

        # Somebody else takes the name as soon as it is free: the old files are not there.
        def taken() -> bool:
            return other.call("PUT", f"/sites/{BASE}/daves", {"visibility": "public"}).status == 201

        until("the name is free", taken, SLACK)
        self.assertTrue(self.is_unknown("daves"))
        files = other.expect(200, "GET", f"/sites/{BASE}/daves/files")
        self.assertEqual(files["files"], [])
        until("the files are deleted", lambda: not self.app.files_with(b"dave: "), GONE)
        self.assertTrue(self.is_unknown("daves"))
        other.delete_account()
        self.assertTrue(self.is_unknown("erins"))

    def test_the_operator_deletes_the_account_while_the_app_is_stopped(self) -> None:
        person = Person(self.app, "frank")
        person.publish("franks", b"frank: " + PAGE)
        self.app.stop()
        self.app.host("user", "delete", "frank")
        # Nobody has to wait for the app: the command takes the site off the web, and the next start deletes the files.
        self.assertTrue(self.is_unknown("franks"))
        self.assertEqual(len(self.app.files_with(b"frank: ")), 1)
        self.app.start()
        until("the files are deleted", lambda: not self.app.files_with(b"frank: "), GONE)
        self.assertTrue(self.is_unknown("franks"))
        self.assertEqual(ask(self.app.stack.lan, APP_HOST, "/api/v1/account").status, 401)


if __name__ == "__main__":
    unittest.main()
