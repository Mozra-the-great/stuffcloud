#!/usr/bin/env python3
"""Crypto misuse gate for product code (#148).

CodeQL's `rust/hard-coded-cryptographic-value` and `rust/weak-sensitive-data-hashing` are
excluded for the whole repository (`.github/codeql/codeql-config.yml`, A-03 SF14 a): every hit
was test data or a legitimate SHA-256, and CodeQL cannot scope a filter to paths. This check
compensates: in product code (Rust outside tests) each of the patterns below may appear only at
the call sites listed in `ALLOWLIST`, each with its reason and the exact number of hits. A new
hit, in a new file or one more in a listed file, fails the build until it is reviewed and listed;
a listed site that went away fails too, so the list stays exact.

Patterns (searched in code only: comments and string literals are blanked first, with the
Rust scanner of `check_cookies.py`):

* `salted-hash`: `hash_password_with_salt(...)`: a password hash with a salt the caller chose.
  The only legitimate salt is a fresh random one per hash.
* `literal-key`: `from_bytes([...])`, `SaltString::from_b64(...)`, `Salt::from(...)`: a key,
  token or salt built from bytes written into the source.
* `sha2`: `Sha224`/`Sha256`/`Sha384`/`Sha512` hashing (`::digest`, `::new`, `::default`,
  `::new_with_prefix`): fine for keys, checksums and lookups, never for passwords.
* `sha1`: SHA-1 in code (`sha1::`, `Sha1`, `Sha1Core`, and the constants of `ring` that name
  it: `ring::digest::SHA1_FOR_LEGACY_USE_ONLY`, `ring::hmac::HMAC_SHA1_FOR_LEGACY_USE_ONLY`, every
  other `*SHA1_FOR_LEGACY_USE_ONLY` of ring's signature and HKDF modules, `PBKDF2_HMAC_SHA1`;
  ring is in the tree through rustls, so neither the manifest scan nor the `deny.toml` ban
  sees it). The one legitimate use is HMAC-SHA1 of
  the TOTP second factor (RFC 6238, A-05, ADR 0020): every authenticator app computes it, and
  HMAC does not rely on the collision resistance that SHA-1 lacks. It may appear only at the
  call sites listed in `ALLOWLIST`, and the `sha1` crate only in the manifests of
  `SHA1_MANIFESTS` (a stale entry fails too). A bare SHA-1 hash for anything else is refused in
  review of that entry.
* `aead`: a cipher (`XChaCha20Poly1305`, `ChaCha20Poly1305`, `Aes256Gcm`, `Aes256GcmSiv`,
  `AES_256_GCM`, ... of RustCrypto and `ring`): the secrets are encrypted in one module (#152).
* `chosen-nonce`: `seal_with_nonce(...)`: encryption with a nonce the caller chose. The only
  legitimate nonce is 24 fresh random bytes per call; the declaration of the function is a hit too.
* `weak-hash`: MD5, MD4 or the legacy SHA-1 crates in code (`md5::`, `Md5`, `sha_1::`,
  `sha1_smol::`, ...) and as a dependency in any `Cargo.toml` (`md5`, `md-5`, `md4`, `sha-1`,
  `sha1_smol`): never allowed, there is no allowlist for it.

Not product code, and not scanned: `crates/*/tests/`, `benches/`, `examples/`, `fuzz/`, files
named `*_tests.rs` (unit test modules included with `#[path]`), and every item behind
`#[cfg(test)]` (a module, a function, an `impl`).

Usage: python3 scripts/ci/check_crypto.py [repository root]
Exit code 0 when clean, 1 with one line per finding.
"""

from __future__ import annotations

import re
import sys
from dataclasses import dataclass
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))

from check_cookies import scan, walk  # noqa: E402


@dataclass(frozen=True)
class Allowed:
    """A reviewed call site: how many hits the file has and why they are fine."""

    count: int
    reason: str


PATTERNS: dict[str, re.Pattern[str]] = {
    "salted-hash": re.compile(r"\bhash_password_with_salt\s*\("),
    "literal-key": re.compile(
        r"\bfrom_bytes\s*\(\s*\[|\bSaltString\s*::\s*from_b64\s*\(|\bSalt\s*::\s*from\s*\("
    ),
    "sha2": re.compile(r"\bSha(?:224|256|384|512)\s*::\s*(?:digest|new|default|new_with_prefix)\b"),
    "sha1": re.compile(
        r"\bsha1\s*::|\bSha1(?:Core)?\b|\b\w*SHA1_FOR_LEGACY_USE_ONLY\b|\bPBKDF2_HMAC_SHA1\b"
    ),
    "aead": re.compile(
        r"\bX?ChaCha(?:20|12|8)Poly1305\b|\bAes(?:128|192|256)(?:Gcm|GcmSiv|Ccm|Siv)\b"
        r"|\bCHACHA20_POLY1305\b|\bAES_(?:128|256)_GCM\b"
    ),
    "chosen-nonce": re.compile(r"\bseal_with_nonce\s*\("),
    "weak-hash": re.compile(r"\b(?:md5|md_5|md4|sha_1|sha1_smol)\s*::|\b(?:Md5|Md4|Md5Core)\b"),
}

# (file, pattern) -> the hits it may have, with the reason. Keep it exact.
ALLOWLIST: dict[tuple[str, str], Allowed] = {
    ("crates/app/src/password.rs", "salted-hash"): Allowed(
        1, "hash_blocking: the salt is 16 fresh bytes from getrandom::fill for every hash"
    ),
    ("crates/app/src/password.rs", "sha2"): Allowed(
        1,
        "list_key: the lookup key into the operator's public offline breached-password list "
        "(the password itself is stored only as Argon2id)",
    ),
    ("crates/app/src/throttle.rs", "sha2"): Allowed(
        1, "account_key: in-memory throttle key of the typed login name, so no name is held"
    ),
    ("crates/app/src/secrets.rs", "chosen-nonce"): Allowed(
        1, "Vault::seal: the nonce is 24 fresh bytes from getrandom::fill for every call"
    ),
    ("crates/core/src/api_token.rs", "literal-key"): Allowed(
        1,
        "documented_example: the public example secret of the API documentation, built only to "
        "refuse it in the bootstrap file and to revoke a token that has it (#337)",
    ),
    ("crates/core/src/keyring.rs", "aead"): Allowed(
        3,
        "Key::cipher (import, return type, constructor): XChaCha20-Poly1305 under a key of the "
        "operator's key file, for the write-only secrets (ADR 0010 addendum)",
    ),
    ("crates/core/src/keyring.rs", "chosen-nonce"): Allowed(
        1, "the declaration of Keyring::seal_with_nonce: `core` has no source of randomness"
    ),
    ("crates/core/src/blocklist.rs", "sha2"): Allowed(
        1,
        "Scan: the SHA-256 of a published file, compared with the list of blocked files; content hashes "
        "and no secrets (ADR 0084)",
    ),
    ("crates/core/src/totp.rs", "sha1"): Allowed(
        2,
        "HmacSha1: the HMAC-SHA1 of RFC 4226/6238 TOTP codes (type alias, one line); keyed with a "
        "160-bit secret, never a bare hash, never for a password or a token",
    ),
    ("crates/oidc/src/request.rs", "sha2"): Allowed(
        1, "challenge: the PKCE challenge of a random 32-byte verifier (RFC 7636 prescribes SHA-256)"
    ),
    ("crates/db/src/auth.rs", "sha2"): Allowed(
        1,
        "token_hash: session, CSRF, invitation, reset and API tokens are 256 random bits, "
        "stored as SHA-256 (no salt or stretching needed at that entropy)",
    ),
    ("crates/db/src/second_factor.rs", "sha2"): Allowed(
        1,
        "recovery_digest: a recovery code is 80 random bits, stored as a SHA-256 over a domain, a "
        "fresh random salt of its own and the code (ADR 0020 addendum, #284; no stretching "
        "needed at that entropy)",
    ),
    ("crates/db/src/store.rs", "sha2"): Allowed(
        1, "etag_for: the strong entity tag of a resource, a content hash and not a secret"
    ),
    ("crates/db/src/migrate.rs", "sha2"): Allowed(
        1, "migration checksums: detect an edited migration file"
    ),
    ("crates/edge-db/src/tests.rs", "literal-key"): Allowed(
        1,
        "a unit test (the module is behind #[cfg(test)] in lib.rs): the made-up id of a text that can "
        "be read once, no key, token or salt (#53; accepted by the owner)",
    ),
}

# The manifests that may depend on the `sha1` crate (HMAC-SHA1 of TOTP only), with the reason.
# The workspace manifest declares the version, `crates/core` uses it. Keep it exact.
SHA1_MANIFESTS: dict[str, str] = {
    "Cargo.toml": "workspace.dependencies: the one version of sha1 behind the HMAC-SHA1 of TOTP (ADR 0020)",
    "crates/core/Cargo.toml": "stuffcloud_core::totp computes the HMAC-SHA1 of RFC 6238 codes (ADR 0020)",
}

WEAK_NAMES = "md5|md-5|md4|sha-1|sha1_smol"
SHA1_NAMES = "sha1"

NOT_PRODUCT = re.compile(r"^(?:crates/[^/]+/(?:tests|benches|examples)/|fuzz/)|_tests\.rs$")
CFG_TEST = re.compile(r"#\s*\[\s*cfg\s*\(\s*test\s*\)\s*\]")
ATTRIBUTE = re.compile(r"\s*#\s*!?\s*(\[)")


def _matching(code: str, open_index: int, opening: str, closing: str) -> int:
    """The index after the bracket that closes the one at `open_index` (the end when none)."""
    depth = 0
    for index in range(open_index, len(code)):
        if code[index] == opening:
            depth += 1
        elif code[index] == closing:
            depth -= 1
            if depth == 0:
                return index + 1
    return len(code)


def without_test_items(code: str) -> str:
    """`code` with every item behind `#[cfg(test)]` blanked (lengths and lines kept)."""
    out = list(code)
    position = 0
    while match := CFG_TEST.search(code, position):
        index = match.end()
        # Further attributes of the same item (`#[path = "..."]`, `#[expect(...)]`).
        while attribute := ATTRIBUTE.match(code, index):
            index = _matching(code, attribute.start(1), "[", "]")
        body = re.compile(r"[{;]").search(code, index)
        end = len(code) if body is None else (
            body.end() if body.group() == ";" else _matching(code, body.start(), "{", "}")
        )
        for blanked in range(match.start(), end):
            if out[blanked] != "\n":
                out[blanked] = " "
        position = end
    return "".join(out)


def hits(source: str) -> dict[str, list[int]]:
    """The lines of every pattern's hits in the product code of a Rust file."""
    code = without_test_items(scan(source).code)
    found: dict[str, list[int]] = {}
    for name, pattern in PATTERNS.items():
        lines = [code[: match.start()].count("\n") + 1 for match in pattern.finditer(code)]
        if lines:
            found[name] = lines
    return found


def check_file(relative: str, source: str) -> list[str]:
    """The findings of one Rust file (nothing for test code)."""
    if NOT_PRODUCT.search(relative):
        return []
    findings: list[str] = []
    for name, lines in hits(source).items():
        allowed = ALLOWLIST.get((relative, name))
        if allowed is None or name == "weak-hash":
            findings.extend(
                f"{relative}:{line}: {name} in product code; review it and list the call site in "
                "ALLOWLIST of scripts/ci/check_crypto.py with its reason"
                for line in lines
            )
        elif len(lines) != allowed.count:
            findings.append(
                f"{relative}:{lines[0]}: {name} has {len(lines)} hit(s), ALLOWLIST expects "
                f"{allowed.count} ({allowed.reason}); review the new one and update the entry"
            )
    return findings


def dependency_lines(text: str, names: str) -> list[int]:
    """The lines of a manifest that declare a dependency named like one of `names` (a `|` list)."""
    inline = re.compile(rf"^[ \t]*(?:{names})[ \t]*(?:=|\.)", re.IGNORECASE | re.MULTILINE)
    table = re.compile(
        rf"^[ \t]*\[[^\]]*dependencies\.(?:{names})\s*\]", re.IGNORECASE | re.MULTILINE
    )
    return sorted(
        text[: match.start()].count("\n") + 1
        for pattern in (inline, table)
        for match in pattern.finditer(text)
    )


def check_manifest(relative: str, text: str) -> list[str]:
    """A weak hash crate as a dependency of any manifest, and `sha1` outside `SHA1_MANIFESTS`."""
    found = [
        (line, "weak-hash dependency (MD5, MD4 or SHA-1)")
        for line in dependency_lines(text, WEAK_NAMES)
    ]
    if relative not in SHA1_MANIFESTS:
        found.extend(
            (line, "sha1 dependency outside SHA1_MANIFESTS of scripts/ci/check_crypto.py")
            for line in dependency_lines(text, SHA1_NAMES)
        )
    return [f"{relative}:{line}: {message}" for line, message in sorted(found)]


def check(root: Path) -> list[str]:
    """Every finding in the repository at `root`, and every allowlist entry that went stale."""
    findings: list[str] = []
    seen: set[tuple[str, str]] = set()
    sha1_seen: set[str] = set()
    for path in walk(root):
        relative = path.relative_to(root).as_posix()
        if path.suffix == ".rs":
            source = path.read_text(encoding="utf-8")
            findings.extend(check_file(relative, source))
            if not NOT_PRODUCT.search(relative):
                seen.update((relative, name) for name in hits(source))
        elif path.name == "Cargo.toml":
            manifest = path.read_text(encoding="utf-8")
            findings.extend(check_manifest(relative, manifest))
            if dependency_lines(manifest, SHA1_NAMES):
                sha1_seen.add(relative)
    findings.extend(
        f"{file}: ALLOWLIST lists {name} ({allowed.reason}), but the file has no such hit any "
        "more; remove the entry"
        for (file, name), allowed in sorted(ALLOWLIST.items())
        if (file, name) not in seen
    )
    findings.extend(
        f"{file}: SHA1_MANIFESTS lists it ({reason}), but the manifest has no sha1 dependency any "
        "more; remove the entry"
        for file, reason in sorted(SHA1_MANIFESTS.items())
        if file not in sha1_seen
    )
    return findings


def main(argv: list[str]) -> int:
    root = Path(argv[1]) if len(argv) > 1 else Path(__file__).resolve().parents[2]
    findings = check(root)
    for finding in findings:
        print(finding)
    if findings:
        print(f"check_crypto: {len(findings)} finding(s)")
        return 1
    print(f"check_crypto: product code clean ({len(ALLOWLIST)} reviewed call sites)")
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv))
