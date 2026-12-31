"""The life of a site with the real app and the real Caddy on the same directories (#49, ADR 0056, ADR 0057, ADR 0058).

    cargo build -p stuffcloud-app
    STUFFCLOUD_CADDY=/path/to/caddy python3 -m unittest discover -s tests/serving

The tests of the crates have a store that fails and a clock that jumps. Here is what they cannot see: that a visitor gets
the page, and that nothing is left of it afterwards.
"""
from __future__ import annotations

import io
import json
import struct
import unittest
import zipfile
import zlib

from harness import APP_HOST, APP_ORIGIN, BASE, HALF_ENTERED_PROXY, OUTER_PROXY, Answer, ask
from hosting import GONE, SLACK, TICK, ZONE, App, Person, until

PAGE = b"<!doctype html><title>the page of a person</title>"
NEXT = b"<!doctype html><title>the next page of a person</title>"


GOOD, EVIL = b"<h1>harmless</h1>", b"<h1>another page</h1>"


def record(mark: bytes, form: str, *numbers: int) -> bytes:
    return b"PK" + mark + struct.pack("<" + form, *numbers)


def local(name: bytes, data: bytes) -> bytes:
    return record(b"\3\4", "5H3I2H", 20, 0x800, 0, 0, 0x21, zlib.crc32(data), len(data), len(data), len(name), 0) + name + data


def line(name: bytes, data: bytes, offset: int, comment: bytes = b"", length: int | None = None) -> bytes:
    size, length = len(data), len(comment) if length is None else length
    head = record(b"\1\2", "6H3I5H2I", 0x314, 20, 0x800, 0, 0, 0x21, zlib.crc32(data), size, size, len(name), 0, length, 0, 0, 0o100644 << 16, offset)
    return head + name + comment


def end(count: int, size: int, offset: int, comment: bytes = b"") -> bytes:
    return record(b"\5\6", "4H2IH", 0, 0, count, count, size, offset, len(comment)) + comment


def in_the_length_of_the_comment() -> bytes:
    """The comment has 0x4b50 bytes, which is `PK`, and goes on with the rest of the mark of an end."""
    length = 0x4B50
    first = local(b"index.html", GOOD)
    start = len(first) + 30 + len(b"data.bin")
    page = local(b"index.html", EVIL)
    directory_length = 46 + len(b"index.html") + 46 + len(b"data.bin")
    # Its comment goes over the directory of the archive up to the second end.
    hidden = page + line(b"index.html", EVIL, start, length=directory_length + 20)
    body = first + local(b"data.bin", hidden)
    directory = line(b"index.html", GOOD, 0) + line(b"data.bin", hidden, len(first))
    place = start + len(page)
    second = end(1, len(body) + directory_length + 20 - place, place, b"x" * (length - 20))
    return body + directory + end(2, directory_length, len(body), second[2:])


def in_the_comment_of_a_line() -> bytes:
    """The last line ends with a ZIP64 end and its locator, right before the end, which does not ask for them."""
    first = local(b"index.html", GOOD)
    place = len(first) + 46 + len(b"index.html")
    page = local(b"index.html", EVIL)
    second = line(b"index.html", EVIL, place)
    at = place + len(page)
    wide = record(b"\6\6", "Q2H2I4Q", 44, 45, 45, 0, 0, 1, 1, len(second), at) + record(b"\6\7", "IQI", 0, at + len(second), 1)
    directory = line(b"index.html", GOOD, 0, page + second + wide)
    return first + directory + end(1, len(directory), len(first))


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

    def test_only_the_local_network_hosts_without_an_account(self) -> None:
        self.app.host("zone", "put", BASE, document={**ZONE, "anonymous_hosting": True})
        self.addCleanup(lambda: self.app.host("zone", "put", BASE, document=ZONE))
        local, outside = "192.168.1.9", "203.0.113.9"
        # 127.0.0.1 is Caddy itself here, so the clients have other addresses of this machine.
        client = "127.0.0.9"
        cases: list[tuple[str, dict[str, str], bool]] = [
            (client, {}, True),
            # A proxy that nobody told Caddy about. It says the truth, and Caddy drops it.
            (client, {"X-Forwarded-For": outside}, False),
            (client, {"X-Forwarded-For": local}, False),
            (client, {"X-Real-Ip": outside}, False),
            # One that is entered in Caddy and in the app.
            (OUTER_PROXY, {"X-Forwarded-For": local}, True),
            (OUTER_PROXY, {"X-Forwarded-For": local, "X-Forwarded-Proto": "https", "X-Real-Ip": local}, True),
            (OUTER_PROXY, {"X-Forwarded-For": outside}, False),
            (OUTER_PROXY, {"X-Real-Ip": local}, False),
            (OUTER_PROXY, {}, False),
            # One that is entered in Caddy only, and a stranger who hides what it says.
            (HALF_ENTERED_PROXY, {"X-Forwarded-For": outside}, False),
            (HALF_ENTERED_PROXY, {"X-Forwarded-For": outside, "Connection": "X-Forwarded-For"}, False),
            (HALF_ENTERED_PROXY, {"X-Forwarded-For": "", "X-Real-Ip": outside}, False),
            (HALF_ENTERED_PROXY, {"X-Forwarded-For": ""}, False),
            # One that names the client in another header and passes on what the client wrote.
            (OUTER_PROXY, {"X-Forwarded-For": local, "X-Real-Ip": outside}, False),
            (OUTER_PROXY, {"X-Forwarded-For": local, "X-Real-Ip": outside, "Connection": "X-Real-Ip"}, False),
            (OUTER_PROXY, {"X-Forwarded-For": local, "Forwarded": f"for={outside}"}, False),
            (OUTER_PROXY, {"X-Forwarded-For": local, "Forwarded": f"for={local};proto=https"}, True),
        ]
        for source, headers, available in cases:
            with self.subTest(source=source, headers=headers):
                answer = ask(self.app.stack.lan, APP_HOST, "/api/v1/anonymous-hosting", headers=headers, source=source)
                self.assertEqual((answer.status, json.loads(answer.body)["available"]), (200, available))

    def test_a_network_of_the_operator_is_local_and_a_doubt_stays_one(self) -> None:
        self.app.host("zone", "put", BASE, document={**ZONE, "anonymous_hosting": True})
        self.addCleanup(lambda: self.app.host("zone", "put", BASE, document=ZONE))
        path = "/api/v1/anonymous-hosting"
        inside, outside = "198.51.100.9", "203.0.113.9"

        def available(headers: dict[str, str], source: str = OUTER_PROXY) -> bool:
            answer = ask(self.app.stack.lan, APP_HOST, path, headers=headers, source=source)
            self.assertEqual(answer.status, 200)
            return bool(json.loads(answer.body)["available"])

        self.assertFalse(available({"X-Forwarded-For": inside}))
        group = {
            "site_megabytes": 10, "site_files": 100, "site_folders": 100, "max_days": 30, "sites": 100, "storage_megabytes": 1000,
            "networks": ["198.51.100.0/24"],
        }
        self.app.host("settings", "put", "anonymous-sites", document=group)
        self.addCleanup(lambda: self.app.host("settings", "delete", "anonymous-sites"))
        for headers, source, expected in (
            ({"X-Forwarded-For": inside}, OUTER_PROXY, True),
            ({"X-Forwarded-For": inside, "X-Real-Ip": inside}, OUTER_PROXY, True),
            ({"X-Forwarded-For": outside}, OUTER_PROXY, False),
            ({"X-Forwarded-For": inside, "X-Real-Ip": outside}, OUTER_PROXY, False),
            ({"X-Forwarded-For": inside, "Cf-Connecting-Ip": inside}, OUTER_PROXY, False),
            # Proxies that Caddy or the app does not know say the same, and nobody believes them.
            ({"X-Forwarded-For": inside}, "127.0.0.9", False),
            ({"X-Forwarded-For": inside}, HALF_ENTERED_PROXY, False),
        ):
            with self.subTest(headers=headers, source=source):
                self.assertEqual(available(headers, source), expected)

    def test_a_text_without_an_account_is_a_page_without_scripts_in_the_local_network(self) -> None:
        self.app.host("zone", "put", BASE, document={**ZONE, "anonymous_hosting": True})
        self.addCleanup(lambda: self.app.host("zone", "put", BASE, document=ZONE))
        session = ask(self.app.stack.lan, APP_HOST, "/api/v1/auth/session", source="127.0.0.9")
        cookies = [value.split(";")[0] for name, value in session.headers if name.lower() == "set-cookie"]
        headers = {
            "Origin": APP_ORIGIN, "X-CSRF-Token": json.loads(session.body)["csrf_token"], "Cookie": "; ".join(cookies), "Content-Type": "application/json",
        }

        def call(status: int, method: str, path: str, document: object = None, **more: str) -> dict[str, object]:
            body = b"" if document is None else json.dumps(document).encode()
            answer = ask(self.app.stack.lan, APP_HOST, f"/api/v1{path}", method, {**headers, **more}, body, source="127.0.0.9")
            self.assertEqual(answer.status, status, answer.body[:500])
            return json.loads(answer.body)

        made = call(201, "POST", "/anonymous-sites", {"zone": BASE})
        key = {"Authorization": f"SiteKey {made['key']}"}
        text = {"title": "Notes", "files": [{"name": "notes.md", "content": "# Tomatoes\n\n![a](https://pictures.example/a.png)"}]}
        call(201, "PUT", "/anonymous-site/text", text, **key)
        name = made["resource"]["meta"]["name"]  # type: ignore[index]
        host = f"{name}.{BASE}"
        page = ask(self.app.stack.lan, host)
        self.assertEqual(page.status, 200)
        self.assertIn(b"Tomatoes", page.body)
        self.assertNotIn(b"<img", page.body)
        policy = page.get("content-security-policy") or ""
        self.assertIn("script-src 'none'", policy)
        raw = ask(self.app.stack.lan, host, "/raw/notes.md.txt")
        self.assertEqual((raw.status, raw.get("content-type")), (200, "text/plain; charset=utf-8"))
        # From outside it is like an address that never had a site.
        found, never = ask(self.app.stack.visitors, host), ask(self.app.stack.visitors, f"never-was-one.{BASE}")
        self.assertEqual(found.comparable(), never.comparable())
        call(200, "DELETE", "/anonymous-site", **key)
        self.assertTrue(self.is_unknown(str(name)))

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

    def test_a_site_from_an_archive_is_what_python_sees_in_it(self) -> None:
        person = Person(self.app, "frank")
        person.expect(201, "PUT", f"/sites/{BASE}/franks", {"visibility": "public"})
        path = f"/sites/{BASE}/franks/archive"

        # Python shows the other page of these two, so nobody may get a site from them.
        for archive in (in_the_length_of_the_comment(), in_the_comment_of_a_line()):
            with zipfile.ZipFile(io.BytesIO(archive)) as other:
                self.assertEqual(other.read("index.html"), EVIL)
            answer = person.call("POST", path, content=archive, kind="application/zip")
            self.assertEqual((answer.status, json.loads(answer.body)["type"].rsplit("#")[-1]), (422, "archive-refused"), answer.body)

        inner = io.BytesIO()
        with zipfile.ZipFile(inner, "w") as archive:
            archive.writestr("index.html", "inner")
        files = {"index.html": PAGE, "a/empty.txt": b"", "a/long.txt": b"a line\n" * 20_000, "inner.zip": inner.getvalue()}
        for method in (zipfile.ZIP_STORED, zipfile.ZIP_DEFLATED):
            whole = io.BytesIO()
            with zipfile.ZipFile(whole, "w", method) as archive:
                archive.mkdir("a")
                for name, content in files.items():
                    # As somebody writes it who does not know how much comes.
                    with archive.open(name, "w", force_zip64=name.endswith(".txt")) as file:
                        file.write(content)
                archive.comment = b"made by a test"
            started = json.loads(person.call("POST", path, content=whole.getvalue(), kind="application/zip").body)
            self.assertEqual(started["archive"]["usage"]["files"], len(files), started)
            version = f"/sites/{BASE}/franks/versions/{started['resource']['meta']['version']['id']}"
            person.expect(200, "POST", f"{version}/publish", {"lifetime": "1h"})
            for name, content in files.items():
                answer = ask(self.app.stack.lan, f"franks.{BASE}", f"/{name}")
                self.assertEqual((answer.status, answer.body), (200, content), name)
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
