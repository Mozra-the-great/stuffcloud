"""Headers, content types and isolation of the serving layer against a real Caddy (H-03, #47, ADR 0049).

    STUFFCLOUD_CADDY=/path/to/caddy python3 -m unittest discover -s tests/serving

What is expected comes from the tables of docs/security/hosting.md, read here on their own: the configuration under test is
generated from `stuffcloud-core`, which has its own test against the same document.
"""
from __future__ import annotations

import contextlib
import html.parser
import itertools
import os
import shutil
import ssl
import threading
import time
import unittest
from collections.abc import Sequence
from pathlib import Path
from urllib.parse import quote, unquote

from harness import (
    APP_HOST, APP_ORIGIN, BASE, CONNECTOR, HALF_ENTERED_PROXY, OUTER_PROXY, REPO, TUNNEL_NAME, Answer, Listener, Row, Stack, Stub, adapted, ask, content_types, header_set,
    tags,
)

CLASSES = {
    "account": "site-account", "anonymous": "site-anonymous", "text": "site-text", "text-pictures": "site-text-pictures",
}
INTERNAL = tuple(f"internal-{name}{end}" for name in CLASSES for end in ("", "-protected"))
PUBLIC = tuple(f"public-{name}{end}" for name in CLASSES if name != "anonymous" for end in ("", "-protected"))
# The texts that can be read once (ADR 0074).
ONCE = tuple(f"{who}-{name}-once" for who in ("internal", "public") for name in ("text", "text-pictures"))
PROTECTED = tuple(kind for kind in (*INTERNAL, *PUBLIC) if kind.endswith("-protected"))
ENTRY = {"Sec-Fetch-Dest": "document", "Sec-Fetch-Mode": "navigate", "Sec-Fetch-Site": "none"}
PASS = {"Cookie": Stub.PASS}
# Written by `crates/text/tests/attack_suite.rs`.
ATTACKS = REPO / "tests/serving/attack_site"
# Headers that pretend to be a proxy, a tunnel or another request.
FORGED = {
    "X-Forwarded-For": "192.0.2.66",
    "X-Forwarded-Host": f"internal-account.{BASE}",
    "X-Forwarded-Proto": "https",
    "X-Forwarded-Port": "443",
    "X-Forwarded-Uri": "/other",
    "X-Forwarded-Method": "POST",
    "X-Forwarded-Server": APP_HOST,
    "Forwarded": f"for=192.0.2.66;host=internal-account.{BASE};proto=https",
    "X-Real-Ip": "192.0.2.66",
    "True-Client-Ip": "192.0.2.66",
    "Cf-Connecting-Ip": "192.0.2.66",
    "Cf-Ray": "0123456789abcdef-XXX",
    "Cf-Visitor": '{"scheme":"https"}',
    "Cf-Warp-Tag-Id": "tunnel",
    "X-Original-Url": "/authorize",
    "X-Rewrite-Url": "/authorize",
    "X-Original-Host": f"internal-account.{BASE}",
}


def host(name: str, base: str = BASE) -> str:
    return f"{name}.{base}"


class ServingTest(unittest.TestCase):
    stack: Stack

    @classmethod
    def setUpClass(cls) -> None:
        cls.stack = Stack()
        cls.addClassCleanup(cls.stack.close)
        for kind in (*INTERNAL, *PUBLIC):
            cls.stack.site(kind, kind)
            cls.stack.file(kind, "dir/index.html", b"<title>dir</title>")
            cls.stack.file(kind, "empty/file.txt")
            cls.stack.file(kind, "style.css", b"body { margin: 0 } " * 200)
        (cls.stack.web / "index.html").write_bytes(b"<title>app</title>")
        (cls.stack.web / "sw.js").write_bytes(b"worker")
        (cls.stack.web / "assets/a-1.js").write_bytes(b"script")
        (cls.stack.root / "outside.txt").write_bytes(b"outside")

    def lan(self, name: str, target: str = "/", **options: object) -> Answer:
        return ask(self.stack.lan, host(name), target, **options)  # type: ignore[arg-type]

    def tunnel(self, name: str, target: str = "/", **options: object) -> Answer:
        return ask(self.stack.tunnel, host(name), target, **options)  # type: ignore[arg-type]

    def assert_page(self, answer: Answer, status: int, message: str = "") -> None:
        self.assertEqual(answer.status, status, message)
        self.assertEqual(answer.policy(), header_set("page"), message)

    def edge_of(self, port: Listener) -> Stub:
        return self.stack.edge_lan if port == self.stack.lan else self.stack.edge_tunnel

    def listeners(self, kind: str) -> list[tuple[str, Listener]]:
        found = [("lan", self.stack.lan)]
        if kind in PUBLIC:
            found.append(("tunnel", self.stack.tunnel))
        return found


class HeaderTest(ServingTest):
    def test_every_answer_of_a_site_has_exactly_the_set_of_its_class(self) -> None:
        for kind in (*INTERNAL, *PUBLIC):
            for listener, port in self.listeners(kind):
                name = CLASSES[kind.split("-", 1)[1].removesuffix("-protected")]
                expected = header_set(name, listener, protected=kind.endswith("-protected"))
                first = ask(port, host(kind), headers=PASS)
                tag = first.get("ETag") or ""
                cases = {
                    "page": (200, "/", {}),
                    "named index": (200, "/index.html", {}),
                    "folder": (200, "/dir/", {}),
                    "folder without its slash": (308, "/dir", {}),
                    "file with a query": (200, "/style.css?v=1", {}),
                    "part": (206, "/style.css", {"Range": "bytes=0-3"}),
                    "impossible part": (416, "/style.css", {"Range": "bytes=999999-"}),
                    "unchanged": (304, "/", {"If-None-Match": tag}),
                    "changed": (412, "/", {"If-Match": '"other"'}),
                    "compressed": (200, "/style.css", {"Accept-Encoding": "gzip"}),
                }
                for (label, (status, target, headers)), method in itertools.product(cases.items(), ("GET", "HEAD")):
                    with self.subTest(kind=kind, listener=listener, case=label, method=method):
                        answer = ask(port, host(kind), target, method, {**PASS, **headers})
                        self.assertEqual(answer.status, status)
                        self.assertEqual(answer.policy(), expected)
                        if status in (200, 206):
                            self.assertIsNotNone(answer.get("Content-Type"))

    def test_pages_of_our_own_have_the_set_page(self) -> None:
        for kind in (*INTERNAL, *PUBLIC):
            for listener, port in self.listeners(kind):
                cases = {
                    "missing file": (404, "/none.txt", "GET", {}),
                    "missing folder": (404, "/none/", "GET", {}),
                    "folder without an index": (404, "/empty/", "GET", {}),
                    "the same without its slash": (404, "/empty", "GET", {}),
                    "service worker": (403, "/sw.js", "GET", {"Service-Worker": "script"}),
                    "other method": (405, "/", "POST", {}),
                    "unknown method": (405, "/style.css", "PROPFIND", {}),
                    "null byte": (404, "/%00", "GET", {}),
                }
                for label, (status, target, method, headers) in cases.items():
                    with self.subTest(kind=kind, listener=listener, case=label):
                        self.assert_page(ask(port, host(kind), target, method, {**PASS, **headers}), status)

    def test_a_page_of_our_own_is_whole_and_says_nothing_of_the_request(self) -> None:
        cases = {
            "unknown": self.lan("unlisted", "/secret-path?q=secret-query"),
            "missing": self.lan("internal-account", "/secret-path?q=secret-query"),
            "worker": self.lan("internal-account", "/secret-path", headers={"Service-Worker": "script"}),
            "error": self.lan("internal-account", "/", method="POST"),
            "interstitial": self.tunnel("public-account", "/secret-path?q=secret-query", headers=ENTRY),
        }
        for label, answer in cases.items():
            with self.subTest(page=label):
                found = list(tags(answer.body))
                self.assertEqual(answer.get("Content-Type"), "text/html; charset=utf-8")
                self.assertTrue(answer.body.startswith(b'<!DOCTYPE html>\n<html lang="en">'))
                self.assertEqual((found.count("title"), found.count("h1"), found.count("main")), (1, 1, 1))
                self.assertLessEqual(
                    set(found), {"html", "head", "meta", "title", "body", "main", "section", "h1", "h2", "p", "a"}
                )
                self.assertIn(b'<section lang="de">', answer.body)
                for word in (b"secret", b"unlisted", b"internal", BASE.encode()):
                    self.assertNotIn(word, answer.body)

    def test_the_app_has_its_own_set(self) -> None:
        cases = {
            "/": (200, "no-cache"),
            "/tools/any": (200, "no-cache"),
            "/sw.js": (200, "no-cache"),
            "/assets/a-1.js": (200, "public, max-age=31536000, immutable"),
            "/assets/none.js": (404, "no-store"),
        }
        for target, (status, cache) in cases.items():
            with self.subTest(target=target):
                answer = ask(self.stack.lan, APP_HOST, target)
                self.assertEqual(answer.status, status)
                self.assertEqual(answer.policy(), {**header_set("app"), "cache-control": cache})

    def test_the_api_keeps_its_headers(self) -> None:
        answer = ask(self.stack.lan, APP_HOST, "/api/v1/any")
        hsts = "strict-transport-security"
        expected = {"content-security-policy": "default-src 'none'", hsts: header_set("app")[hsts]}
        self.assertEqual(answer.policy(), {**expected})


class ContentTypeTest(ServingTest):
    """Every extension of the table on both classes, in both cases."""

    def check(self, site: str, row: Row, how: str, path: str) -> None:
        answer = self.lan(site, f"/{quote(path)}")
        if how == "refuse":
            self.assert_page(answer, 404, path)
            return
        plain = "text/plain; charset=utf-8" if how == "text" else row.content_type
        self.assertEqual((answer.status, answer.get("Content-Type")), (200, plain), path)
        self.assertEqual(answer.get("Content-Disposition"), "attachment" if how == "download" else None, path)
        self.assertEqual(answer.get("X-Content-Type-Options"), "nosniff", path)
        self.assertEqual(answer.body, path.encode(), path)

    def test_every_row(self) -> None:
        rows = content_types()
        self.assertGreater(len(rows), 30)
        self.assertEqual(rows[-1].extensions, ("*",))
        for row in rows:
            extensions = (".unknown", "", ".htmlx", ".\u017fvg") if row.extensions == ("*",) else [f".{e}" for e in row.extensions]
            for extension in extensions:
                paths = {f"a.png.html{extension}" if extension else "a", f"dir.html/FILE{extension.upper()}"}
                if extension in (".unknown", "", ".htmlx", ".\u017fvg"):
                    paths = {f"x{extension}", f"dir.html/x{extension}"}
                for path, site in itertools.product(paths, ("internal-anonymous", "internal-account", "internal-text")):
                    self.stack.file(site, path, path.encode())
                    how = row.account if site == "internal-account" else row.anonymous
                    with self.subTest(site=site, path=path):
                        self.check(site, row, how, path)

    def test_the_content_does_not_change_the_type(self) -> None:
        self.stack.file("internal-anonymous", "polyglot.png", b"<script>alert(1)</script>")
        self.stack.file("internal-anonymous", "polyglot", b"<html><script>alert(1)</script>")
        self.assertEqual(self.lan("internal-anonymous", "/polyglot.png").get("Content-Type"), "image/png")
        self.assertEqual(self.lan("internal-anonymous", "/polyglot").get("Content-Type"), "application/octet-stream")

    def test_names_that_mean_something_to_a_server(self) -> None:
        names = (
            "50% off.txt", "a b.txt", "ü/ß.txt", "[x].txt", "x+y=z&a;b.txt", "#1.txt", "{http.request.host}.txt",
            "{env.PATH}.txt", "$1.txt", "~.txt", "Caddyfile.txt",
        )
        for name in names:
            with self.subTest(name=name):
                self.stack.file("internal-account", name, name.encode())
                answer = self.lan("internal-account", f"/{quote(name)}")
                self.assertEqual((answer.status, answer.body), (200, name.encode()))
        self.stack.file("internal-account", "50% {x} #/index.html", b"odd folder")
        self.assertEqual(self.lan("internal-account", f"/{quote('50% {x} #')}/").body, b"odd folder")
        moved = self.lan("internal-account", f"/{quote('50% {x} #')}?a=b")
        self.assertEqual((moved.status, moved.get("Location")), (308, f"/{quote('50% {x} #')}/?a=b"))


class Elements(html.parser.HTMLParser):
    """Every element of a page with its attributes, as a reader sees them that is not ours."""

    def __init__(self, page: str) -> None:
        super().__init__(convert_charrefs=True)
        self.found: list[tuple[str, dict[str, str | None]]] = []
        self.feed(page)
        self.close()

    def handle_starttag(self, tag: str, attrs: list[tuple[str, str | None]]) -> None:
        self.found.append((tag, dict(attrs)))


class TextTest(ServingTest):
    """The site of a text that is full of attacks (#51, ADR 0064), as `crates/text` makes it. It is served by the rules of every other
    site; that a text cannot do harm must not depend on the class of its site, so both are tried."""

    SITES = ("internal-anonymous", "internal-account")
    ELEMENTS = frozenset(
        "a blockquote body br code del div em h1 h2 h3 h4 h5 h6 head hr html li main meta nav ol p pre section span strong style "
        "table tbody td th thead title tr ul".split()
    )

    @classmethod
    def setUpClass(cls) -> None:
        super().setUpClass()
        for path in ATTACKS.rglob("*"):
            if path.is_file():
                for site in cls.SITES:
                    cls.stack.file(site, path.relative_to(ATTACKS).as_posix(), path.read_bytes())

    def test_the_page_has_harmless_elements_only(self) -> None:
        for site in self.SITES:
            answer = self.lan(site)
            self.assertEqual((answer.status, answer.get("Content-Type")), (200, "text/html; charset=utf-8"))
            self.assertEqual(answer.body, (ATTACKS / "index.html").read_bytes())
            found = Elements(answer.body.decode("utf-8")).found
            self.assertGreater(len(found), 200)
            for tag, attributes in found:
                with self.subTest(tag=tag, attributes=attributes):
                    self.assertIn(tag, self.ELEMENTS)
                    self.assertFalse([name for name in attributes if name.startswith("on") or name in ("style", "src", "srcdoc", "action")])
                    self.assertRegex(attributes.get("href") or "#", r"\A(#|raw/|https://evil\.example/)")

    def test_every_raw_file_is_plain_text(self) -> None:
        page = Elements((ATTACKS / "index.html").read_text(encoding="utf-8")).found
        links = [href for tag, attributes in page if tag == "a" and (href := attributes["href"] or "").startswith("raw/")]
        files = {path.name: path.read_bytes() for path in (ATTACKS / "raw").iterdir()}
        self.assertEqual({unquote(link.removeprefix("raw/")) for link in links}, set(files))
        self.assertEqual(len(links), len(files))
        for site, link in itertools.product(self.SITES, links):
            with self.subTest(site=site, link=link):
                answer = self.lan(site, f"/{link}")
                self.assertEqual((answer.status, answer.get("Content-Type")), (200, "text/plain; charset=utf-8"))
                self.assertEqual(answer.get("X-Content-Type-Options"), "nosniff")
                self.assertIsNone(answer.get("Content-Disposition"))
                self.assertEqual(answer.body, files[unquote(link.removeprefix("raw/"))])


class ConversionTest(ServingTest):
    """A text that becomes a site with files has them for a moment behind the route of a text (ADR 0071). Nothing of them runs until the route
    is that of a site with files. The browsers say the same in web/apps/web/e2e/serving."""

    def test_no_script_runs_behind_the_route_of_a_text(self) -> None:
        kinds = ("internal-text", "internal-text-pictures", "internal-account")
        for kind in kinds:
            self.stack.file(kind, "index.html", b"<script>document.title = 'ran'</script><script src='/app.js'></script>")
            self.stack.file(kind, "app.js", b"document.title = 'ran'")
        for kind in kinds:
            text = kind != "internal-account"
            page, script = self.lan(kind), self.lan(kind, "/app.js")
            with self.subTest(kind=kind):
                self.assertEqual((page.status, page.get("Content-Type")), (200, "text/html; charset=utf-8"))
                rules = dict(rule.strip().partition(" ")[::2] for rule in (page.get("Content-Security-Policy") or "").split(";"))
                self.assertEqual(rules.get("script-src", rules.get("default-src")) == "'none'", text)
                self.assertEqual(script.status, 200)
                self.assertEqual(script.get("Content-Type"), f"text/{'plain' if text else 'javascript'}; charset=utf-8")
                self.assertEqual(script.get("X-Content-Type-Options"), "nosniff")


class ProxyInFrontTest(ServingTest):
    """What `app` is told about another proxy in front of the LAN listener. By the address alone everybody behind it would look like a client
    in the local network (ADR 0083)."""
    MARK = "X-Stuffcloud-Unknown-Proxy"
    CLIENT = "192.0.2.66"
    HEADERS = (
        "X-Forwarded-For", "Forwarded", "X-Real-Ip", "True-Client-Ip", "X-Client-Ip", "X-Original-Forwarded-For", "X-Forwarded-Host",
        "X-Forwarded-Port", "X-Forwarded-Proto", "X-Forwarded-Server", "Via", "Cf-Connecting-Ip",
    )

    def told(self, headers: dict[str, str] | Sequence[tuple[str, str]], source: str = "127.0.0.1") -> tuple[str | None, str | None]:
        """The mark, and who the client is."""
        before = len(self.stack.app.received)
        self.assertEqual(ask(self.stack.lan, APP_HOST, "/api/v1/any", headers=headers, source=source).status, 200)
        self.assertEqual(len(self.stack.app.received), before + 1)
        received = self.stack.app.received[-1]
        return received.get(self.MARK), received.get("X-Forwarded-For")

    def test_a_client_that_comes_by_itself_has_no_mark(self) -> None:
        for headers in ({}, {self.MARK: "1"}, {self.MARK: ""}, {"User-Agent": "any", "X-Any": "1"}):
            with self.subTest(headers=headers):
                self.assertEqual(self.told(headers), (None, "127.0.0.1"))

    def test_a_proxy_that_caddy_does_not_know_has_the_mark(self) -> None:
        for name in self.HEADERS:
            for value in (self.CLIENT, ""):
                # A header that is named in `Connection` does not reach `app`. The mark does.
                for more in ({}, {self.MARK: "0"}, {"Connection": f"{self.MARK}, {name}"}):
                    with self.subTest(name=name, value=value, more=more):
                        # Caddy drops the name of the client: this is why there is a mark.
                        self.assertEqual(self.told({name: value, **more}), ("1", "127.0.0.1"))

    def test_a_trusted_proxy_that_names_its_client_has_no_mark(self) -> None:
        for more in ({}, {self.MARK: "1"}, {name: "any" for name in self.HEADERS[1:]}):
            with self.subTest(more=more):
                told = self.told({"X-Forwarded-For": self.CLIENT, **more}, OUTER_PROXY)
                self.assertEqual(told, (None, f"{self.CLIENT}, {OUTER_PROXY}"))

    def test_a_trusted_proxy_that_names_nobody_has_the_mark(self) -> None:
        for name in self.HEADERS[1:]:
            with self.subTest(name=name):
                self.assertEqual(self.told({name: self.CLIENT}, OUTER_PROXY), ("1", OUTER_PROXY))

    def test_a_name_that_does_not_reach_app_is_none(self) -> None:
        """Caddy drops what `Connection` names before it writes the header, so `app` would see the address of the proxy alone."""
        client = ("X-Forwarded-For", self.CLIENT)
        cases: dict[str, list[tuple[str, str]]] = {
            "empty": [("X-Forwarded-For", "")],
            "blank": [("X-Forwarded-For", "  ")],
            "only commas": [("X-Forwarded-For", " , ,")],
            "two that are empty": [("X-Forwarded-For", ""), ("X-Forwarded-For", "")],
            "named": [client, ("Connection", "X-Forwarded-For")],
            "named in lower case": [client, ("Connection", "close, x-forwarded-for")],
            "named in the second line": [client, ("Connection", "close"), ("Connection", "X-FORWARDED-FOR")],
            "named in the first line": [client, ("Connection", "X-Forwarded-For"), ("Connection", "close")],
            "another one is named": [client, ("X-Real-Ip", self.CLIENT), ("Connection", "X-Real-Ip")],
        }
        for proxy in (OUTER_PROXY, HALF_ENTERED_PROXY):
            for what, headers in cases.items():
                with self.subTest(what=what, proxy=proxy):
                    self.assertEqual(self.told(headers, proxy)[0], "1")
        # One line that is empty hides no other, and what a proxy usually says in `Connection` is no reason.
        for headers in (
            [("X-Forwarded-For", ""), client], [client, ("X-Forwarded-For", "")], [client, ("Connection", "close")],
            [("X-Forwarded-For", "2001:db8::9")], [("X-Forwarded-For", "::"), client],
        ):
            with self.subTest(headers=headers):
                mark, names = self.told(headers, OUTER_PROXY)
                self.assertIsNone(mark)
                self.assertIn(headers[0][1] or self.CLIENT, names or "")

    def test_without_a_header_an_entered_address_is_a_client_like_any_other(self) -> None:
        """Whoever enters the whole local network in `trusted_proxies` has its clients there. A proxy is in the list of `app` too, which refuses it."""
        self.assertEqual(self.told({}, OUTER_PROXY), (None, OUTER_PROXY))


class ListenerTest(ServingTest):
    def test_the_tunnel_answers_every_other_name_alike(self) -> None:
        names = [host(kind) for kind in INTERNAL]
        names += [
            APP_HOST, BASE, TUNNEL_NAME, f"{APP_HOST}:443", host("internal-account").upper(), host("public-account") + ".",
            host("x." + "public-account"), host("public-account.internal-account"), "127.0.0.1", "localhost", "[::1]",
            host("public-account", "example.net"), host("a" * 63), host("a" * 300), host("-"), "", "public-account",
            host(".."), host("%2e%2e"), "*." + BASE, host("public-account") + "/../internal-account",
        ]
        targets = (
            "/", "/index.html", "/style.css", "/none", "/dir", "/api/v1/auth/session", "/assets/a-1.js", "/.stuffcloud/report",
            "/.stuffcloud/unlock", "/authorize", "/%2e%2e/", "/?a=b",
        )
        headers: tuple[dict[str, str], ...] = ({}, ENTRY, {"Service-Worker": "script"}, PASS, FORGED)
        before = len(self.stack.received())
        for target, method, extra in itertools.product(targets, ("GET", "HEAD", "POST", "OPTIONS", "DELETE"), headers):
            unknown = ask(self.stack.tunnel, "nobody.invalid", target, method, extra)
            self.assert_page(unknown, 404)
            for name in names:
                answer = ask(self.stack.tunnel, name, target, method, extra)
                if answer.status == 400:
                    # A host that is none: refused by the HTTP server before any rule of ours, on every name alike.
                    self.assertIn(name, {"", host("public-account") + "/../internal-account"})
                    continue
                self.assertEqual(answer.comparable(), unknown.comparable(), (name, target, method, extra))
        self.assertEqual(len(self.stack.received()), before, "something reached `edge` or `app`")

    def test_the_tunnel_never_names_the_app(self) -> None:
        for kind, target, extra in itertools.product(PUBLIC, ("/", "/dir", "/none", "/.stuffcloud/report"), ({}, ENTRY, PASS)):
            answer = self.tunnel(kind, target, headers=extra)
            self.assertNotIn(APP_HOST, repr(answer.headers) + repr(answer.body))

    def test_the_target_may_name_the_host_and_counts(self) -> None:
        # RFC 9112: an address in the request line replaces the Host header.
        inside = ask(self.stack.tunnel, host("public-account"), f"http://{host('internal-account')}/")
        self.assertEqual(inside.comparable(), ask(self.stack.tunnel, "nobody.invalid").comparable())

    def test_the_lan_serves_every_site_and_the_app(self) -> None:
        for kind in (*INTERNAL, *PUBLIC):
            answer = self.lan(kind, headers=PASS)
            self.assertEqual((answer.status, answer.body), (200, f"<title>{kind}</title>".encode()))
        self.assertEqual(ask(self.stack.lan, APP_HOST).body, b"<title>app</title>")

    def test_no_header_moves_a_request_to_the_other_side(self) -> None:
        for kind, port in itertools.product((*INTERNAL, *PUBLIC), (self.stack.lan, self.stack.tunnel)):
            plain = ask(port, host(kind), headers=PASS)
            for source in ("127.0.0.1", CONNECTOR):
                forged = ask(port, host(kind), headers={**PASS, **FORGED}, source=source)
                self.assertEqual(forged.comparable(), plain.comparable(), (kind, port, source))

    def test_no_route_of_the_app_on_a_site_or_an_unknown_name(self) -> None:
        before = len(self.stack.app.received)
        for name in ("public-account", "internal-account", "nobody"):
            self.assert_page(self.lan(name, "/api/v1/auth/session"), 404)
            self.assert_page(self.lan(name, "/assets/a-1.js"), 404)
        self.assertEqual(len(self.stack.app.received), before)

    def test_dns_rebinding_reaches_nothing(self) -> None:
        for name in ("attacker.example.net", "127.0.0.1", "localhost", "stuff.example.org.example.net"):
            self.assert_page(ask(self.stack.lan, name), 404, name)


class PathTest(ServingTest):
    def test_no_way_out_of_the_directory_of_a_site(self) -> None:
        ups = ("..", "%2e%2e", "%2E.", ".%2e", "..%2f..", "%2e%2e%2f%2e%2e", "..\\..", "%5c..%5c..", "%252e%252e", "...", "..;")
        ends = ("internal-anonymous/style.css", "outside.txt", "routes/", f"files/{BASE}/internal-anonymous/index.html", "etc/passwd")
        for port, name in ((self.stack.lan, "internal-account"), (self.stack.tunnel, "public-account")):
            own = f"<title>{name}</title>".encode()
            for up, count, end, start in itertools.product(ups, (1, 2, 3, 12), ends, ("/", "/dir/", "//", "/./")):
                target = start + (up + "/") * count + end
                answer = ask(port, host(name), target)
                self.assertIn(answer.status, (308, 400, 404), target)
                self.assertNotIn(b"outside", answer.body)
                self.assertNotIn(own, answer.body)

    def test_a_redirect_stays_on_the_site(self) -> None:
        for target in ("//example.net/..", "//dir", "/\\example.net", "//example.net/%2e%2e/dir", "/dir//", "///dir"):
            answer = self.lan("internal-account", target)
            location = answer.get("Location")
            if location is not None:
                self.assertRegex(location, r"^/([^/\\]|$)", target)

    def test_a_name_with_a_dot_in_front_is_never_served(self) -> None:
        for path in (".env", ".git/config", "dir/.htpasswd", ".well-known/acme-challenge/x", ".stuffcloud/x", ".stuffcloud/report"):
            for name, port in (("internal-account", self.stack.lan), ("public-account", self.stack.tunnel)):
                self.stack.file(name, path, b"hidden")
                for target in (f"/{path}", f"/{path.replace('.', '%2e')}", f"/dir/../{path}", f"//{path}"):
                    with self.subTest(name=name, target=target):
                        answer = ask(port, host(name), target)
                        self.assertNotIn(b"hidden", answer.body)
                        if "report" not in path:
                            self.assert_page(answer, 404)

    def test_a_link_is_followed_so_the_store_must_never_hold_one(self) -> None:
        # Not a wish but how Caddy is (HT-07, ADR 0048): the store refuses a tree with a link in it, and only `app` can write
        # there. When this test fails, Caddy has learned to refuse them, and the rule has a second lock.
        for name, port in (("internal-account", self.stack.lan), ("public-account", self.stack.tunnel)):
            os.symlink(self.stack.root / "outside.txt", self.stack.files / BASE / name / "link.txt")
            self.assertEqual(ask(port, host(name), "/link.txt").body, b"outside")
            # Under a name that is refused, a link opens nothing either.
            os.symlink(self.stack.root / "outside.txt", self.stack.files / BASE / name / ".link.txt")
            self.assert_page(ask(port, host(name), "/.link.txt"), 404)

    def test_no_listing(self) -> None:
        self.assertNotIn(b"file.txt", self.lan("internal-account", "/empty/").body)


class RouteTest(ServingTest):
    """The file that switches a site on decides, at every request."""

    def move(self, name: str, old: str, new: str) -> None:
        directory = self.stack.routes / BASE
        os.rename(directory / f"{name}.{old}", directory / f"{name}.{new}")

    def test_a_change_counts_from_the_next_request_on(self) -> None:
        self.stack.site("moving", "internal-account")
        unknown = self.tunnel("nobody").comparable()
        self.assertEqual(self.tunnel("moving").comparable(), unknown)
        for _ in range(50):
            self.move("moving", "internal-account", "public-account")
            self.assertEqual(self.tunnel("moving").status, 200)
            self.move("moving", "public-account", "public-account-protected")
            self.assertEqual(self.tunnel("moving").status, 401)
            self.move("moving", "public-account-protected", "internal-account")
            self.assertEqual(self.tunnel("moving").comparable(), unknown)
            self.assertEqual(self.lan("moving").status, 200)
        os.remove(self.stack.routes / BASE / "moving.internal-account")
        self.assertEqual(self.lan("moving").comparable(), self.lan("nobody").comparable())

    def test_under_load_nobody_gets_it_after_it_was_taken_back(self) -> None:
        self.stack.site("busy", "public-account")
        # Odd while the site is internal for sure: raised after it became so and before it is opened again. An answer counts
        # only when the number is the same odd one before the request and after it, however slow the machine is.
        phase = [0]
        late: list[int] = []
        judged: list[int] = []
        stop = threading.Event()

        def visit() -> None:
            while not stop.is_set():
                before = phase[0]
                status = self.tunnel("busy").status
                if before % 2 == 1 and phase[0] == before:
                    judged.append(status)
                    if status != 404:
                        late.append(status)

        visitors = [threading.Thread(target=visit) for _ in range(4)]
        for visitor in visitors:
            visitor.start()
        for _ in range(100):
            self.move("busy", "public-account", "internal-account")
            phase[0] += 1
            time.sleep(0.01)
            phase[0] += 1
            self.move("busy", "internal-account", "public-account")
        stop.set()
        for visitor in visitors:
            visitor.join()
        self.assertEqual(late, [])
        self.assertGreater(len(judged), 0)

    def test_two_files_for_one_site_never_open_it(self) -> None:
        for other in INTERNAL:
            for public in PUBLIC:
                name = f"twice-{other}-{public}"[:63].rstrip("-")
                self.stack.site(name, public)
                self.stack.site(name, other)
                self.assertEqual(self.tunnel(name, headers=PASS).comparable(), self.tunnel("nobody", headers=PASS).comparable(), name)
        self.stack.site("both", "internal-account")
        self.stack.site("both", "internal-account-protected")
        self.assertEqual(self.lan("both").status, 401)
        # The admin has just forbidden pictures, and only one of the two files is changed.
        for listener, listens, visibility in (("lan", self.stack.lan, "internal"), ("tunnel", self.stack.tunnel, "public")):
            name = f"both-{visibility}"
            self.stack.site(name, f"{visibility}-text-pictures")
            self.stack.site(name, f"{visibility}-text")
            self.assertEqual(ask(listens, host(name), headers=PASS).policy(), header_set("site-text", listener))

    def test_what_no_rule_knows_is_not_served(self) -> None:
        self.stack.file("filesonly", "index.html")
        self.stack.site("odd", "public-anonymous")
        self.stack.site("odd2", "public")
        for port in (self.stack.lan, self.stack.tunnel):
            unknown = ask(port, host("nobody")).comparable()
            for name in ("filesonly", "odd", "odd2"):
                self.assertEqual(ask(port, host(name)).comparable(), unknown, name)

    def test_a_site_without_files_is_an_unknown_name(self) -> None:
        kinds = ("public-account", "public-account-protected", "internal-account", "internal-anonymous-protected")
        for kind in kinds:
            (self.stack.routes / BASE / f"empty-{kind}.{kind}").touch()
        # A file where the directory should be is no site either.
        (self.stack.files / BASE).mkdir(exist_ok=True)
        (self.stack.files / BASE / "empty-public-account").write_text("no directory", encoding="utf-8")
        for port, kind, headers in itertools.product(
            (self.stack.lan, self.stack.tunnel), kinds, ({}, ENTRY, {"Service-Worker": "script"})
        ):
            for target in ("/", "/index.html", "/.stuffcloud/report"):
                with self.subTest(port=port, kind=kind, headers=headers, target=target):
                    answer = ask(port, host(f"empty-{kind}"), target, headers=headers).comparable()
                    self.assertEqual(answer, ask(port, host("nobody"), target, headers=headers).comparable())
        self.stack.file("empty-internal-account", "index.html", b"<title>here now</title>")
        self.assertIn(b"here now", ask(self.stack.lan, host("empty-internal-account")).body)

    def test_a_site_belongs_to_its_base(self) -> None:
        self.stack.site("shared", "public-account", "web.example.net")
        self.assertEqual(ask(self.stack.tunnel, "shared.web.example.net").status, 200)
        for name in ("shared.example.net", f"shared.{BASE}", "web.example.net", "a.shared.web.example.net"):
            self.assert_page(ask(self.stack.tunnel, name), 404, name)


class InterstitialTest(ServingTest):
    def test_an_entry_from_outside_gets_the_warning(self) -> None:
        for (listener, port), site in itertools.product((("lan", self.stack.lan), ("tunnel", self.stack.tunnel)), ("none", "cross-site", "same-site")):
            with self.subTest(listener=listener, site=site):
                answer = ask(port, host("public-account"), "/dir/?a=b", headers={**ENTRY, "Sec-Fetch-Site": site})
                self.assert_page(answer, 200)
                self.assertIn(b'<a href="">Continue', answer.body)
                self.assertIn(b'<a href="/.stuffcloud/report">', answer.body)

    def test_everything_else_passes(self) -> None:
        for headers in (
            {},
            {**ENTRY, "Sec-Fetch-Site": "same-origin"},
            {"Sec-Fetch-Dest": "document"},
            {"Sec-Fetch-Dest": "iframe", "Sec-Fetch-Site": "cross-site"},
            {"Sec-Fetch-Dest": "image", "Sec-Fetch-Site": "same-origin"},
        ):
            answer = self.tunnel("public-account", headers=headers)
            self.assertEqual(answer.body, b"<title>public-account</title>", headers)
            self.assertIn("Sec-Fetch-Dest, Sec-Fetch-Site", answer.get("Vary") or "")

    def test_internal_sites_have_none(self) -> None:
        for kind in INTERNAL:
            answer = self.lan(kind, headers={**ENTRY, **PASS})
            self.assertEqual(answer.body, f"<title>{kind}</title>".encode())
            self.assertNotIn("Sec-Fetch", answer.get("Vary") or "")

    def test_the_zone_can_switch_it_off(self) -> None:
        self.stack.site("quiet", "public-account", "web.example.com")
        self.assertIn(b"Continue", ask(self.stack.tunnel, "quiet.web.example.com", headers=ENTRY).body)
        (self.stack.routes / "web.example.com/.no-interstitial").touch()
        self.assertEqual(ask(self.stack.tunnel, "quiet.web.example.com", headers=ENTRY).body, b"<title>quiet</title>")
        self.assertIn(b"Continue", self.tunnel("public-account", headers=ENTRY).body)

    def test_it_comes_before_the_password(self) -> None:
        before = len(self.stack.edge_tunnel.received)
        self.assert_page(self.tunnel("public-account-protected", headers=ENTRY), 200)
        self.assertEqual(len(self.stack.edge_tunnel.received), before)


class EdgeTest(ServingTest):
    def test_every_path_of_a_protected_site_asks_first(self) -> None:
        for kind in PROTECTED:
            for _, port in self.listeners(kind):
                for target, method in itertools.product(("/", "/style.css", "/dir", "/none", "/%2e%2e/", "/a//b"), ("GET", "HEAD", "POST")):
                    with self.subTest(kind=kind, target=target, method=method):
                        answer = ask(port, host(kind), target, method, {"Cookie": "__Host-stuffcloud-site=wrong"})
                        if answer.status == 404:
                            self.assertIn("%2e", target)
                            continue
                        self.assertEqual(answer.status, 401)
                        self.assertEqual(answer.policy(), header_set("page-form"))

    def test_what_edge_is_told(self) -> None:
        for port in (self.stack.lan, self.stack.tunnel):
            other = self.stack.edge_tunnel if port == self.stack.lan else self.stack.edge_lan
            quiet = len(other.received)
            ask(port, host("public-account-protected"), "/dir/?a=b", headers={**FORGED, **PASS})
            asked = self.edge_of(port).received[-1]
            self.assertEqual((asked.method, asked.target, asked.body), ("GET", "/authorize", b""))
            self.assertEqual(asked.get("Host"), host("public-account-protected"))
            self.assertEqual(asked.get("Cookie"), Stub.PASS)
            self.assertEqual(asked.get("X-Forwarded-Method"), "GET")
            self.assertEqual(asked.get("X-Forwarded-Uri"), "/dir/?a=b")
            ask(port, host("public-account"), "/.stuffcloud/report", "POST", FORGED, b"why=spam")
            sent = self.edge_of(port).received[-1]
            self.assertEqual((sent.method, sent.target, sent.body), ("POST", "/.stuffcloud/report", b"why=spam"))
            for received in (asked, sent):
                self.assertEqual(received.get("X-Forwarded-For"), "127.0.0.1")
                self.assertNotIn("192.0.2.66", repr(received))
                for name in ("Forwarded", "X-Real-Ip", "True-Client-Ip", "Cf-Connecting-Ip", "Cf-Ray", "X-Forwarded-Server"):
                    self.assertIsNone(received.get(name), name)
            self.assertEqual(len(other.received), quiet, "the other port of `edge` was asked")

    def test_only_the_connector_names_the_client(self) -> None:
        cases = {
            (self.stack.tunnel, CONNECTOR): "192.0.2.66",
            (self.stack.tunnel, "127.0.0.1"): "127.0.0.1",
            (self.stack.lan, CONNECTOR): CONNECTOR,
        }
        for (port, source), client in cases.items():
            for name, target in (("public-account", "/.stuffcloud/report"), ("public-account-protected", "/")):
                ask(port, host(name), target, headers=FORGED, source=source)
                self.assertEqual(self.edge_of(port).received[-1].get("X-Forwarded-For"), client, (port, source, name))

    def test_the_routes_and_no_other(self) -> None:
        open_ = {("GET", "/.stuffcloud/report"), ("POST", "/.stuffcloud/report"), ("POST", "/.stuffcloud/unlock")}
        targets = (
            "/.stuffcloud/report", "/.stuffcloud/unlock", "/.stuffcloud/view", "/.stuffcloud/", "/.stuffcloud", "/.stuffcloud/authorize",
            "/.stuffcloud/report/", "/.stuffcloud/report/x", "/.stuffcloud/text", "/authorize",
        )
        for method, target, name in itertools.product(("GET", "HEAD", "POST", "PUT", "DELETE"), targets, ("public-account", "internal-account")):
            before = len(self.stack.edge_lan.received)
            answer = self.lan(name, target, method=method)
            reached = len(self.stack.edge_lan.received) > before
            self.assertEqual(reached, (method, target) in open_, (method, target))
            if reached:
                self.assertEqual({**header_set("page-form"), **answer.policy()}, answer.policy())
            else:
                self.assertIn(answer.status, (404, 405))
                self.assertEqual(answer.policy(), header_set("page"))

    def test_edge_gets_the_path_of_its_route_and_not_what_the_client_wrote(self) -> None:
        # Caddy compares a cleaned path (#492). A server that reads the original one otherwise could find another route in it.
        ways = (
            "/.stuffcloud/{0}", "/.STUFFCLOUD/{1}", "/x/../.stuffcloud/{0}", "/.stuffcloud/%{2:02x}{3}", "/authorize%2f..%2f.stuffcloud/{0}",
            "//.stuffcloud//{0}", "/%2estuffcloud/{0}", "/.stuffcloud/./{0}", "/authorize/../.stuffcloud/{0}", "/.stuffcloud%2f{0}",
        )
        for port, name in ((self.stack.lan, "internal-account"), (self.stack.tunnel, "public-account")):
            received = self.edge_of(port).received
            for route, method in (("report", "GET"), ("report", "POST"), ("unlock", "POST")):
                cases = [(way, "", "") for way in ways]
                cases += [(ways[4], "?", ""), (ways[4], "?a=/authorize&b=%2f..", ""), (ways[4], "", f"http://{host(name)}")]
                for way, query, origin in cases:
                    target = origin + way.format(route, route.upper(), ord(route[0]), route[1:]) + query
                    with self.subTest(target=target, method=method):
                        before = len(received)
                        answer = ask(port, host(name), target, method)
                        self.assertIn(answer.status, (200, 303))
                        self.assertEqual(len(received), before + 1)
                        self.assertEqual((received[-1].method, received[-1].target), (method, f"/.stuffcloud/{route}{query}"))

    def test_the_cookie_of_the_password_reaches_the_visitor_from_its_route_only(self) -> None:
        answer = self.lan("internal-account-protected", "/.stuffcloud/unlock", method="POST", body=b"password=x")
        self.assertEqual((answer.status, answer.get("Location")), (303, "/"))
        self.assertTrue((answer.get("Set-Cookie") or "").startswith(Stub.PASS))
        inside = self.lan("internal-account-protected", headers=PASS)
        self.assertIsNone(inside.get("Set-Cookie"))
        self.assertIsNone(inside.get("X-Stub"))

    def test_a_large_form_is_refused(self) -> None:
        self.assertEqual(self.lan("internal-account", "/.stuffcloud/report", method="POST", body=b"x" * 64_000).status, 200)
        self.assert_page(self.lan("internal-account", "/.stuffcloud/report", method="POST", body=b"x" * 64_001), 413)

    def test_edge_hears_of_a_form_when_all_of_it_is_here(self) -> None:
        edge = self.stack.edge_lan
        before, body = edge.begun, b"x" * 20_000
        head = f"POST /.stuffcloud/unlock HTTP/1.1\r\nHost: {host('internal-account-protected')}\r\nContent-Length: {len(body)}\r\n\r\n"
        with self.stack.lan.connect() as connection:
            connection.sendall(head.encode() + body[:-1])
            time.sleep(0.5)
            self.assertEqual(edge.begun, before)
            connection.sendall(body[-1:])
            self.assertTrue(connection.recv(4096).startswith(b"HTTP/1.1 303 "))
        self.assertEqual((edge.begun, edge.received[-1].body), (before + 1, body))

    def test_nobody_passes_while_edge_is_down(self) -> None:
        port = self.stack.lan_without_edge
        for kind in PROTECTED:
            self.assert_page(ask(port, host(kind), headers=PASS), 502, kind)
        self.assert_page(ask(port, host("internal-account"), "/.stuffcloud/report"), 502)
        self.assertEqual(ask(port, host("internal-account")).status, 200)


class OnceTest(ServingTest):
    """A text that can be read once (#53, ADR 0074): Caddy sends its page only when `edge` names it, and nothing of it otherwise."""

    TEXT = "0123456789abcdef" * 2
    PAGE = b"<!DOCTYPE html><title>the text itself</title>" + b"<p>carrots</p>" * 100
    HEADER = "X-Stuffcloud-Text"

    @classmethod
    def setUpClass(cls) -> None:
        super().setUpClass()
        for kind in ONCE:
            (cls.stack.routes / BASE / f"{kind}.{kind}").touch()
            cls.stack.file(kind, f"{cls.TEXT}/index.html", cls.PAGE)
            cls.stack.file(kind, f"{cls.TEXT}/raw/notes.md.txt", b"carrots")

    def ways(self) -> list[tuple[str, str, Listener]]:
        found = [(kind, "lan", self.stack.lan) for kind in ONCE]
        return found + [(kind, "tunnel", self.stack.tunnel) for kind in ONCE if kind.startswith("public")]

    def answers(self, status: int, **more: str) -> None:
        for stub in (self.stack.edge_lan, self.stack.edge_tunnel):
            stub.view = (status, {name.replace("_", "-"): value for name, value in more.items()})

    def view(self, port: Listener, kind: str, headers: dict[str, str] | None = None) -> Answer:
        return ask(port, host(kind), "/.stuffcloud/view", "POST", headers or {}, b"read=once")

    def test_no_path_leads_to_a_file(self) -> None:
        targets = (
            f"/{self.TEXT}/index.html", f"/{self.TEXT}/", f"/{self.TEXT}", f"/{self.TEXT}/raw/notes.md.txt", "/index.html", "/raw/notes.md.txt",
            f"/{self.TEXT.upper()}/index.html", f"/x/../{self.TEXT}/index.html", f"/%30{self.TEXT[1:]}/index.html", f"//{self.TEXT}//index.html",
            "/.stuffcloud/text", "/.stuffcloud/view", "/.stuffcloud/x",
        )
        self.answers(200, X_Stuffcloud_Text=self.TEXT)
        for (kind, _, port), target, method in itertools.product(self.ways(), targets, ("GET", "HEAD", "POST")):
            if (method, target) == ("POST", "/.stuffcloud/view"):
                continue
            with self.subTest(kind=kind, target=target, method=method):
                # `PASS`: also for whoever `edge` lets in.
                answer = ask(port, host(kind), target, method, {**PASS, self.HEADER: self.TEXT})
                self.assert_page(answer, 404)
                self.assertNotIn(b"carrots", answer.body)

    def test_the_first_page_is_that_of_edge(self) -> None:
        for kind, listener, port in self.ways():
            stub = self.stack.edge_lan if listener == "lan" else self.stack.edge_tunnel
            for method, target in itertools.product(("GET", "HEAD"), ("/", "/?a=/authorize", "//")):
                with self.subTest(kind=kind, listener=listener, method=method, target=target):
                    answer = ask(port, host(kind), target, method, {**PASS, self.HEADER: self.TEXT})
                    self.assertEqual((answer.status, answer.policy()), (200, header_set("page-form")))
                    asked = stub.received[-1]
                    self.assertEqual((asked.method, asked.target.partition("?")[0], asked.body), (method, "/.stuffcloud/text", b""))
                    self.assertEqual((asked.get("Cookie"), asked.get("Host"), asked.get(self.HEADER)), (Stub.PASS, host(kind), None))
            if kind.startswith("public"):
                self.assertIn(b"Continue", ask(port, host(kind), headers=ENTRY).body)

    def test_the_page_goes_out_whole_when_edge_names_it(self) -> None:
        self.answers(200, X_Stuffcloud_Text=self.TEXT, X_Stub="must not reach the visitor", Set_Cookie="a=b")
        for kind, listener, port in self.ways():
            name = CLASSES[kind.split("-", 1)[1].removesuffix("-once")]
            tricks = ({}, {"Range": "bytes=0-3"}, {"If-None-Match": "*"}, {"If-Modified-Since": "Fri, 01 Jan 2100 00:00:00 GMT"}, {"If-Match": '"x"'})
            for headers in tricks:
                with self.subTest(kind=kind, listener=listener, headers=headers):
                    answer = self.view(port, kind, headers)
                    self.assertEqual((answer.status, answer.body), (200, self.PAGE))
                    self.assertEqual(answer.policy(), header_set(name, listener, protected=True))
                    self.assertEqual((answer.get("Cache-Control"), answer.get("Content-Type")), ("no-store", "text/html; charset=utf-8"))
                    for hidden in ("Etag", "Last-Modified", "Accept-Ranges", "Set-Cookie", self.HEADER):
                        self.assertIsNone(answer.get(hidden), hidden)
            packed = self.view(port, kind, {"Accept-Encoding": "gzip"})
            self.assertEqual((packed.status, packed.get("Content-Encoding")), (200, "gzip"))

    def test_every_other_answer_of_edge_is_passed_on(self) -> None:
        for status in (400, 401, 403, 404, 410, 413, 429, 503):
            # Named all the same: only 200 counts.
            self.answers(status, X_Stuffcloud_Text=self.TEXT)
            for kind, _, port in self.ways():
                with self.subTest(kind=kind, status=status):
                    answer = self.view(port, kind)
                    self.assertEqual((answer.status, answer.body), (status, b"<title>edge</title>"))
                    self.assertIsNone(answer.get(self.HEADER))

    def test_what_edge_cannot_have_meant_opens_nothing(self) -> None:
        (self.stack.files / "carrots.html").write_bytes(self.PAGE)
        named = (
            "", "x", self.TEXT[1:], self.TEXT + "0", self.TEXT.upper(), f"../{self.TEXT}", f"{self.TEXT}/raw", f"..%2f{self.TEXT}", "../../..",
            f"{self.TEXT}, {self.TEXT}", "f" * 32,
        )
        for name in named:
            self.answers(200, X_Stuffcloud_Text=name)
            for kind, _, port in self.ways():
                with self.subTest(kind=kind, name=name):
                    answer = self.view(port, kind)
                    self.assert_page(answer, 404 if name == "f" * 32 else 502)
        self.answers(200)
        for kind, _, port in self.ways():
            self.assert_page(self.view(port, kind, {self.HEADER: self.TEXT}), 502, kind)

    def test_nobody_reads_while_edge_is_down(self) -> None:
        for kind in ONCE:
            for method, target in (("GET", "/"), ("POST", "/.stuffcloud/view")):
                self.assert_page(ask(self.stack.lan_without_edge, host(kind), target, method, PASS), 502, kind)

    def test_the_header_of_a_visitor_is_dropped_on_every_site(self) -> None:
        for port in (self.stack.lan, self.stack.tunnel):
            for kind, target, method in (
                ("public-text-once", "/", "GET"), ("public-text-once", "/.stuffcloud/view", "POST"), ("public-account", "/.stuffcloud/report", "POST"),
                ("public-account-protected", "/", "GET"), ("public-account-protected", "/.stuffcloud/unlock", "POST"),
            ):
                for name in (self.HEADER, self.HEADER.lower(), self.HEADER.upper()):
                    ask(port, host(kind), target, method, {name: self.TEXT})
                    received = self.edge_of(port).received[-1]
                    self.assertIsNone(received.get(self.HEADER), (kind, target))

    def test_a_large_form_is_refused_before_edge_hears_of_it(self) -> None:
        before = len(self.stack.edge_lan.received)
        answer = self.lan("internal-text-once", "/.stuffcloud/view", method="POST", body=b"x" * 64_001)
        self.assert_page(answer, 413)
        self.assertEqual(len(self.stack.edge_lan.received), before)

    def test_edge_gets_the_path_of_its_route(self) -> None:
        self.answers(410)
        for target in ("/.stuffcloud/view?a=b", "/.STUFFCLOUD/VIEW", "/x/../.stuffcloud/view", "/.stuffcloud/%76iew", "//.stuffcloud//view"):
            with self.subTest(target=target):
                self.assertEqual(self.lan("internal-text-once", target, method="POST").status, 410)
                asked = self.stack.edge_lan.received[-1]
                self.assertEqual((asked.method, asked.target.partition("?")[0]), ("POST", "/.stuffcloud/view"))

    def test_the_strictest_of_two_routes_counts(self) -> None:
        for other in ("internal-text", "public-text", "internal-text-protected"):
            name = f"two-{other}"
            self.stack.site(name, other)
            (self.stack.routes / BASE / f"{name}.internal-text-once").touch()
            answer = self.lan(name, "/index.html", headers=PASS)
            self.assert_page(answer, 404, other)


class TunnelTlsTest(ServingTest):
    """The way from the connector to the tunnel listener (ADR 0051)."""

    def test_plain_http_is_refused(self) -> None:
        before = len(self.stack.received())
        for name in ("public-account", "public-account-protected", "nobody"):
            answer = b""
            with Listener(self.stack.tunnel.port).connect(CONNECTOR) as connection:
                connection.sendall(f"GET / HTTP/1.1\r\nHost: {host(name)}\r\nCookie: {Stub.PASS}\r\n\r\n".encode())
                # The server hangs up without reading the request, which may arrive as a reset.
                with contextlib.suppress(ConnectionResetError):
                    while part := connection.recv(4096):
                        answer += part
            self.assertEqual(answer, b"HTTP/1.0 400 Bad Request\r\n\r\nClient sent an HTTP request to an HTTPS server.\n")
        self.assertEqual(len(self.stack.received()), before)

    def test_a_certificate_of_another_authority_is_refused(self) -> None:
        with self.assertRaises(ssl.SSLCertVerificationError):
            Listener(self.stack.tunnel.port, self.stack.authorities / "local/root.crt").connect()
        public = ssl.create_default_context()
        public.minimum_version = ssl.TLSVersion.TLSv1_2
        with self.assertRaises(ssl.SSLCertVerificationError):
            public.wrap_socket(Listener(self.stack.tunnel.port).connect(), server_hostname=TUNNEL_NAME)

    def test_no_other_name_has_a_certificate(self) -> None:
        for name in (host("public-account"), APP_HOST, "localhost", "127.0.0.1", "stuffcloud.internal"):
            with self.assertRaises(ssl.SSLError, msg=name) as refused:
                self.stack.tunnel.connect(name=name)
            # The listener ends it, before there is a certificate to look at.
            self.assertNotIsInstance(refused.exception, ssl.SSLCertVerificationError)

    def test_tls_1_3_and_nothing_older(self) -> None:
        with self.stack.tunnel.connect() as connection:
            self.assertEqual(connection.version(), "TLSv1.3")  # type: ignore[attr-defined]
        # One of its own: `trusting` hands out the same one to everybody.
        context = ssl.create_default_context(cafile=str(self.stack.tunnel.root))
        context.minimum_version = context.maximum_version = ssl.TLSVersion.TLSv1_2
        with self.assertRaises(ssl.SSLError), Listener(self.stack.tunnel.port).connect() as connection:
            context.wrap_socket(connection, server_hostname=TUNNEL_NAME)

    def test_the_dev_stack_says_the_same(self) -> None:
        names = {
            "STUFFCLOUD_APP_HOST": "stuff.localhost", "STUFFCLOUD_MAIL_HOST": "mail.localhost", "STUFFCLOUD_SITES_BASE": "sites.localhost",
            "STUFFCLOUD_APP_ORIGIN": "http://stuff.localhost:8080",
        }
        servers = adapted(REPO / "docker/caddy/Caddyfile.dev", names)["apps"]["http"]["servers"].values()
        (tunnel,) = (server for server in servers if server["listen"] == [":8090"])
        policies = tunnel["tls_connection_policies"]
        self.assertEqual([policy.get("protocol_min") for policy in policies], ["tls1.3"] * len(policies))
        # The last one is for every other name.
        self.assertEqual([policy.get("match") for policy in policies], [{"sni": [TUNNEL_NAME]}, None])

    def test_a_connector_written_in_go(self) -> None:
        self.assertEqual(ask(self.stack.visitors, host("public-account")).body, b"<title>public-account</title>")
        self.assert_page(ask(self.stack.visitors, host("internal-account")), 404)
        self.assertEqual(ask(self.stack.stranger, host("public-account")).status, 502)

    def test_the_private_keys_are_for_their_owner_only(self) -> None:
        keys = list((self.stack.root / "data").rglob("*.key"))
        self.assertIn(self.stack.authorities / "stuffcloud-tunnel/root.key", keys)
        for key in keys:
            self.assertEqual(key.stat().st_mode & 0o077, 0, key.name)
        assert self.stack.tunnel.root is not None
        self.assertNotIn("PRIVATE", self.stack.tunnel.root.read_text(encoding="ascii"))
        self.stack.log.flush()
        self.assertNotIn("PRIVATE KEY", (self.stack.root / "caddy.log").read_text(encoding="utf-8"))


class TunnelWithSiteCertificatesTest(unittest.TestCase):
    """Caddy has the certificates of the sites as well, for the LAN listener. They are there for the whole program."""

    stack: Stack

    @classmethod
    def setUpClass(cls) -> None:
        cls.stack = Stack(tls=True)
        cls.addClassCleanup(cls.stack.close)
        cls.stack.site("public-account", "public-account")

    def shake(self, name: str | None, version: ssl.TLSVersion, trusted: Path) -> str | None:
        """Greets the tunnel listener with exactly this version of TLS; without a name, the client asks for none."""
        context = ssl.create_default_context(cafile=str(trusted))
        context.minimum_version = context.maximum_version = version
        context.check_hostname = name is not None
        with Listener(self.stack.tunnel.port).connect() as connection:
            with context.wrap_socket(connection, server_hostname=name) as secured:
                return secured.version()

    def test_no_name_gets_an_older_version(self) -> None:
        own, sites = (self.stack.authorities / name / "root.crt" for name in ("stuffcloud-tunnel", "local"))
        names = ((TUNNEL_NAME, own), (host("public-account"), sites), (host("nobody"), sites), (APP_HOST, sites), ("other.invalid", sites), (None, sites))
        for name, trusted in names:
            with self.subTest(name=name):
                with self.assertRaises(ssl.SSLError) as refused:
                    self.shake(name, ssl.TLSVersion.TLSv1_2, trusted)
                # Because of the version, and not because there is no certificate.
                self.assertEqual(refused.exception.reason, "TLSV1_ALERT_PROTOCOL_VERSION")

    def test_another_name_gets_the_certificate_that_caddy_has_and_the_connector_refuses_it(self) -> None:
        # What is left, and why it is harmless: ADR 0051, addendum.
        own, sites = (self.stack.authorities / name / "root.crt" for name in ("stuffcloud-tunnel", "local"))
        self.assertEqual(self.shake(host("public-account"), ssl.TLSVersion.TLSv1_3, sites), "TLSv1.3")
        with self.assertRaises(ssl.SSLCertVerificationError):
            self.shake(host("public-account"), ssl.TLSVersion.TLSv1_3, own)
        self.assertEqual(ask(self.stack.tunnel, host("public-account")).status, 200)


class TunnelRenewalTest(unittest.TestCase):
    """What the connector notices of new certificates: nothing, as long as the storage of Caddy is there."""

    def setUp(self) -> None:
        self.stack = Stack()
        self.addCleanup(self.stack.close)
        assert self.stack.tunnel.root is not None
        # The connector reads the file when it starts, and never again.
        self.known = Listener(self.stack.tunnel.port, self.stack.root / "known.crt")
        shutil.copyfile(self.stack.tunnel.root, self.stack.root / "known.crt")

    def certificate(self, listener: Listener) -> bytes:
        with listener.connect() as connection:
            return connection.getpeercert(binary_form=True) or b""  # type: ignore[attr-defined]

    def test_a_new_start_and_a_renewal_keep_the_root(self) -> None:
        first = self.certificate(self.known)
        self.stack.stop()
        self.stack.start()
        self.assertEqual(self.certificate(self.known), first)
        self.stack.stop()
        # What Caddy renews by itself: the certificate twice a day, the intermediate one once a week.
        shutil.rmtree(self.stack.root / "data/certificates")
        for name in ("intermediate.crt", "intermediate.key"):
            (self.stack.authorities / "stuffcloud-tunnel" / name).unlink()
        self.stack.start()
        self.assertNotEqual(self.certificate(self.known), first)

    def test_with_an_empty_storage_the_old_root_is_refused(self) -> None:
        self.stack.stop()
        for directory in (self.stack.root / "data").iterdir():
            if directory.is_dir():
                shutil.rmtree(directory)
        self.stack.start()
        with self.assertRaises(ssl.SSLCertVerificationError):
            self.known.connect()
        self.assertNotEqual(self.certificate(self.stack.tunnel), b"")


class LogTest(ServingTest):
    def test_the_log_has_no_cookie_and_no_name(self) -> None:
        self.lan("internal-account-protected", "/?secret-query", headers=PASS)
        self.stack.log.flush()
        text = (self.stack.root / "caddy.log").read_text(encoding="utf-8")
        for word in (Stub.PASS, "secret-query"):
            self.assertNotIn(word, text)


if __name__ == "__main__":
    unittest.main()
