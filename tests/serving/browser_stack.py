"""The stack of the browser tests (web/apps/web/e2e/serving): the real Caddy over TLS, with a few made-up sites.

    STUFFCLOUD_CADDY=/path/to/caddy python3 tests/serving/browser_stack.py

Prints one line of JSON with the ports; `tunnel` is where a visitor of the tunnel provider arrives, with a connector and the
tunnel listener behind it. Each line on standard input is answered with what the stub of `app` has got so
far. The end of standard input ends it, so it never outlives the tests.

TLS because the rules depend on it: `https:` in a policy, `__Host-` cookies and service workers mean something else, or
nothing, over plain HTTP. The certificates come from a certificate authority that Caddy makes up for the run. Browsers
ask nobody for a name below `localhost`, so it needs no DNS.
"""
from __future__ import annotations

import json
import sys

from harness import REPO, Stack

BASE = "sites.localhost"
APP_HOST = f"stuff.{BASE}"
SITES = {
    "garden": "internal-account",
    "blog": "internal-account",
    "leaflet": "internal-anonymous",
    "public": "public-account",
}
# The site of a text with every attack (crates/text/tests/attack_suite.rs).
TEXT = "text"
# The same with the pictures it names, and once more on a site whose headers forbid nothing: what the page itself keeps.
PICTURES = {"pictures": "internal-text-pictures", "forbidden": "internal-text", "unguarded": "internal-account"}
# A text in the moment in which it becomes a site with files: they are there, and the route is still that of a text (ADR 0071).
CONVERTED = {"converted": "internal-text", "converted-pictures": "internal-text-pictures"}
ATTACKS = REPO / "tests/serving/attack_site"

PAGE = b"""<!DOCTYPE html>
<html lang="en">
<title>before</title>
<h1>Welcome</h1>
<p><a href="/second.html">Second page</a></p>
<script>document.title = 'the script ran';</script>
</html>
"""
SECOND = b"""<!DOCTYPE html>
<html lang="en">
<title>second</title>
<h1>Second page</h1>
<p><a href="/">Back to the start</a></p>
</html>
"""
APP = b"""<!DOCTYPE html>
<html lang="en">
<title>app</title>
<h1>The app</h1>
</html>
"""
# A site that is after the cookie of the app. Its title says what it can see.
THIEF = b"""<!DOCTYPE html>
<html lang="en">
<title>before</title>
<h1>Cookies</h1>
<script>
document.cookie = 'own=1; Path=/; Secure';
document.cookie = '__Host-stuffcloud-session=forged; Path=/; Secure';
document.cookie = '__Host-stuffcloud-session=forged; Path=/; Secure; Domain=sites.localhost';
document.title = document.cookie;
</script>
</html>
"""
# A page with every plain way to run a script.
SCRIPTED = b"""<!DOCTYPE html>
<html lang="en">
<title>before</title>
<h1 onclick="document.title = 'the click ran'">Welcome</h1>
<script>document.title = 'the script ran';</script>
<script src="/app.js"></script>
</html>
"""
PICTURE = b'<svg xmlns="http://www.w3.org/2000/svg" width="8" height="8"><rect width="8" height="8"/></svg>'
WORKER = b"self.addEventListener('fetch', () => undefined);\n"


def main() -> None:
    stack = Stack(base=BASE, app_host=APP_HOST, tls=True)
    try:
        for name, kind in SITES.items():
            stack.site(name, kind)
            for path, content in (
                ("index.html", PAGE),
                ("second.html", SECOND),
                ("cookies.html", THIEF),
                ("picture.svg", PICTURE),
                ("script.js", b"globalThis.loaded = true;\n"),
                ("sw.js", WORKER),
            ):
                stack.file(name, path, content)
        stack.site(TEXT, "internal-text")
        for name, kind in (*CONVERTED.items(), ("unconverted", "internal-account")):
            stack.site(name, kind)
            stack.file(name, "index.html", SCRIPTED)
            stack.file(name, "app.js", b"document.title = 'the file ran';\n")
        for name, kind in PICTURES.items():
            stack.site(name, kind)
            stack.file(name, "index.html", (ATTACKS / "pictures.html").read_bytes())
        for path in ATTACKS.rglob("*"):
            if path.is_file():
                stack.file(TEXT, path.relative_to(ATTACKS).as_posix(), path.read_bytes())
        # The same as a page that somebody made: here it runs.
        stack.file("garden", "attacks.html", (ATTACKS / "raw/attacks.html.txt").read_bytes())
        (stack.web / "index.html").write_bytes(APP)
        (stack.web / "sw.js").write_bytes(WORKER)
        (stack.web / "assets/picture.svg").write_bytes(PICTURE)
        (stack.web / "assets/script.js").write_bytes(b"globalThis.loaded = true;\n")
        print(json.dumps({"lan": stack.lan.port, "tunnel": stack.visitors.port}), flush=True)
        for _line in sys.stdin:
            received = [{"target": one.target, "cookie": one.get("Cookie")} for one in stack.app.received]
            print(json.dumps(received), flush=True)
    finally:
        stack.close()


if __name__ == "__main__":
    main()
