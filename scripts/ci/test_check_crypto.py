"""Tests of check_crypto.py (the crypto misuse gate for product code, #148).

Every pattern has a fixture that must fail the gate, and one that shows where it does not look.
"""

from __future__ import annotations

import io
import sys
import tempfile
import tomllib
import unittest
from contextlib import contextmanager, redirect_stdout
from collections.abc import Iterator
from pathlib import Path
from unittest import mock

sys.path.insert(0, str(Path(__file__).resolve().parent))

import check_crypto  # noqa: E402

PRODUCT = "crates/app/src/sessions.rs"
PASSWORD = "crates/app/src/password.rs"
TOTP = "crates/core/src/totp.rs"
REPOSITORY = Path(__file__).resolve().parents[2]


@contextmanager
def only(allowlist: dict[tuple[str, str], check_crypto.Allowed]) -> Iterator[None]:
    """The gate with this allowlist and no listed SHA-1 manifest (for a temporary tree)."""
    with (
        mock.patch.dict(check_crypto.ALLOWLIST, allowlist, clear=True),
        mock.patch.dict(check_crypto.SHA1_MANIFESTS, {}, clear=True),
    ):
        yield


# One fixture per pattern; each must be a finding in product code.
FAILING = {
    "salted-hash": 'fn f() { argon2.hash_password_with_salt(p, b"fixed salt 16 b"); }',
    "literal-key": "fn f() -> Token { Token::from_bytes([7; 32]) }",
    "literal-key ": 'fn f() { let s = SaltString::from_b64("c2FsdHNhbHQ"); }',
    "literal-key  ": "fn f() { let s = Salt::from(x); }",
    "sha2": "fn f() { let d = Sha256::digest(password.as_bytes()); }",
    "sha2 ": "fn f() { let h = sha2::Sha512::new(); }",
    "sha2  ": "fn f() { let h = Sha384 :: default(); }",
    "weak-hash": "fn f() { let d = md5::compute(data); }",
    "sha1": "fn f() { let h = <Sha1 as Digest>::new(); }",
    "sha1  ": "fn f() { let h = sha1 :: compute(data); }",
    "sha1 ": "fn f() { let h = Sha1Core::default(); }",
    "sha1   ": "fn f() { let d = ring::digest::digest(&ring::digest::SHA1_FOR_LEGACY_USE_ONLY, data); }",
    "sha1    ": "fn f() { let k = hmac::Key::new(hmac::HMAC_SHA1_FOR_LEGACY_USE_ONLY, key); }",
    "sha1     ": "fn f() { let a = &signature::RSA_PKCS1_2048_8192_SHA1_FOR_LEGACY_USE_ONLY; }",
    "sha1      ": "fn f() { pbkdf2::derive(pbkdf2::PBKDF2_HMAC_SHA1, n, salt, p, &mut out); }",
    "weak-hash ": "fn f() { let h = sha_1::compute(data); }",
    "weak-hash  ": "fn f() { let h = Md5::new(); }",
    "weak-hash   ": "fn f() { let h = md_5::compute(data); }",
    "weak-hash    ": "fn f() { let h = Md4::new(); }",
    "weak-hash     ": "fn f() { let h = sha1_smol::compute(data); }",
    "aead": "fn f() { let c = XChaCha20Poly1305::new(key); }",
    "aead ": "fn f() { let c = ChaCha20Poly1305::new(key); }",
    "aead  ": "fn f() { let c = Aes256Gcm::new(key); }",
    "aead   ": "fn f() { let c = Aes128GcmSiv::new(key); }",
    "aead    ": "fn f() { let k = UnboundKey::new(&aead::AES_256_GCM, key); }",
    "aead     ": "fn f() { let k = UnboundKey::new(&aead::CHACHA20_POLY1305, key); }",
    "chosen-nonce": "fn f() { ring.seal_with_nonce([0; 24], place, secret); }",
}


class PatternTest(unittest.TestCase):
    def test_every_pattern_fails_in_product_code(self) -> None:
        for label, source in FAILING.items():
            name = label.strip()
            with self.subTest(label):
                findings = check_crypto.check_file(PRODUCT, source)
                self.assertEqual(len(findings), 1, findings)
                self.assertIn(f"{PRODUCT}:1: {name} in product code", findings[0])

    def test_a_finding_names_its_line(self) -> None:
        source = "fn a() {}\n\nfn b() { Sha256::digest(x); Sha256::new(); }\n"
        self.assertEqual(
            [finding.split(" ")[0] for finding in check_crypto.check_file(PRODUCT, source)],
            [f"{PRODUCT}:3:", f"{PRODUCT}:3:"],
        )

    def test_comments_strings_and_lookalikes_are_ignored(self) -> None:
        source = (
            "// Sha256::digest(x) and hash_password_with_salt( in a comment\n"
            "/* md5:: from_bytes([1]) */\n"
            'fn f() { let s = "Sha256::new() md5::compute"; let t = r#"Sha1"#; }\n'
            "fn g() { my_hash_password_with_salt_x(); Sha256Digest::new(); from_bytes(buffer); }\n"
            "fn h() { let sha1_like = 1; let md5sum = 2; }\n"
            "fn i() { let legacy = SHA256_FOR_LEGACY_USE_ONLY; let x = SHA1_FOR_LEGACY_USE_ONLY_NOT; }\n"
            "fn j() { let a = SHA1_FOR_LEGACY_USE; let b = PBKDF2_HMAC_SHA1_X; let c = PBKDF2_HMAC_SHA256; }\n"
            "// ring::digest::SHA1_FOR_LEGACY_USE_ONLY and PBKDF2_HMAC_SHA1 in a comment\n"
            'fn k() { let s = "HMAC_SHA1_FOR_LEGACY_USE_ONLY"; }\n'
            "// XChaCha20Poly1305::new and seal_with_nonce( in a comment\n"
            "fn l() { let a = Aes256GcmLike; reseal_with_nonce(x); let f = seal_with_nonce; }\n"
        )
        self.assertEqual(check_crypto.check_file(PRODUCT, source), [])

    def test_test_code_is_not_scanned(self) -> None:
        bad = FAILING["sha2"]
        for relative in (
            "crates/app/tests/integration/accounts.rs",
            "crates/core/tests/regression.rs",
            "crates/app/benches/hash.rs",
            "crates/app/examples/demo.rs",
            "fuzz/fuzz_targets/account.rs",
            "crates/db/src/accounts_tests.rs",
        ):
            with self.subTest(relative):
                self.assertEqual(check_crypto.check_file(relative, bad), [])
        # The same file name outside a test location is product code.
        self.assertEqual(len(check_crypto.check_file("crates/app/src/tests_helper.rs", bad)), 1)

    def test_items_behind_cfg_test_are_not_scanned(self) -> None:
        source = (
            "fn product() {}\n"
            "#[cfg(test)]\n"
            "mod tests {\n"
            "    fn inner() { if x { Sha256::digest(b) } else { Token::from_bytes([1; 32]) } }\n"
            "}\n"
            "#[cfg(test)]\n"
            '#[path = "x_tests.rs"]\n'
            "mod more;\n"
            "#[cfg(test)]\n"
            '#[expect(clippy::unwrap_used, reason = "[test]")]\n'
            "fn helper() { md5::compute(x); }\n"
            "# [ cfg ( test ) ]\n"
            "impl Thing { fn f() { Sha512::new(); } }\n"
            "fn after() { Sha256::new(); }\n"
        )
        findings = check_crypto.check_file(PRODUCT, source)
        self.assertEqual(len(findings), 1, findings)
        self.assertTrue(findings[0].startswith(f"{PRODUCT}:14: sha2"), findings)

    def test_an_unterminated_test_item_blanks_to_the_end(self) -> None:
        self.assertEqual(check_crypto.check_file(PRODUCT, "#[cfg(test)]\nmod t { Sha256::new();"), [])
        self.assertEqual(check_crypto.check_file(PRODUCT, "#[cfg(test)]\n#[path"), [])
        self.assertEqual(check_crypto.without_test_items("#[cfg(test)]"), " " * 12)

    def test_the_code_before_a_test_item_stays(self) -> None:
        self.assertEqual(check_crypto.without_test_items("a();\n#[cfg(test)]\nmod t;\nb();"), f"a();\n{' ' * 12}\n{' ' * 6}\nb();")


class AllowlistTest(unittest.TestCase):
    def test_every_entry_has_a_reason_and_a_count(self) -> None:
        for (file, name), allowed in check_crypto.ALLOWLIST.items():
            with self.subTest(file):
                self.assertIn(name, check_crypto.PATTERNS)
                self.assertNotEqual(name, "weak-hash")
                self.assertGreaterEqual(allowed.count, 1)
                self.assertGreater(len(allowed.reason), 20)

    def test_a_listed_site_passes_with_its_count_only(self) -> None:
        one = "fn list_key() { Sha256::digest(x) }\n"
        self.assertEqual(check_crypto.check_file(PASSWORD, one), [])
        two = one + "fn store(p: &str) { Sha256::digest(p) }\n"
        findings = check_crypto.check_file(PASSWORD, two)
        self.assertEqual(len(findings), 1)
        self.assertIn("sha2 has 2 hit(s), ALLOWLIST expects 1", findings[0])
        # The allowance is per pattern: another pattern in the same file is a finding.
        literal = one + "fn k() -> Token { Token::from_bytes([1; 32]) }\n"
        self.assertEqual(len(check_crypto.check_file(PASSWORD, literal)), 1)

    def test_sha1_passes_only_at_the_listed_site_and_count(self) -> None:
        alias = "type HmacSha1 = Hmac<sha1::Sha1>;\n"
        self.assertEqual(check_crypto.check_file(TOTP, alias), [])
        findings = check_crypto.check_file(TOTP, alias + "fn f() { let h = Sha1::new(); }\n")
        self.assertEqual(len(findings), 1)
        self.assertIn("sha1 has 3 hit(s), ALLOWLIST expects 2", findings[0])
        # Another file gets one finding per hit.
        elsewhere = check_crypto.check_file(PRODUCT, alias)
        self.assertEqual(len(elsewhere), 2)
        self.assertTrue(all("sha1 in product code" in finding for finding in elsewhere))

    def test_a_ring_constant_is_one_more_hit_at_the_totp_site_and_a_finding_elsewhere(self) -> None:
        alias = "type HmacSha1 = Hmac<sha1::Sha1>;\n"
        ring = "fn f() { let k = hmac::Key::new(hmac::HMAC_SHA1_FOR_LEGACY_USE_ONLY, key); }\n"
        # At the listed site the count of the allowlist no longer matches: it is reviewed.
        findings = check_crypto.check_file(TOTP, alias + ring)
        self.assertEqual(len(findings), 1)
        self.assertIn("sha1 has 3 hit(s), ALLOWLIST expects 2", findings[0])
        # Anywhere else it is a finding of its own, with its line.
        elsewhere = check_crypto.check_file(PRODUCT, "\n" + ring)
        self.assertEqual(len(elsewhere), 1)
        self.assertTrue(elsewhere[0].startswith(f"{PRODUCT}:2: sha1 in product code"), elsewhere)

    def test_weak_hashes_are_never_allowed(self) -> None:
        listed = {(PASSWORD, "weak-hash"): check_crypto.Allowed(1, "a reason that is long enough")}
        with mock.patch.dict(check_crypto.ALLOWLIST, listed):
            self.assertEqual(len(check_crypto.check_file(PASSWORD, FAILING["weak-hash"])), 1)


class ManifestTest(unittest.TestCase):
    def test_weak_hash_dependencies_fail(self) -> None:
        for manifest in (
            '[dependencies]\nmd5 = "0.7"\n',
            '[dependencies]\nmd-5 = { version = "0.10" }\n',
            '[dev-dependencies]\nsha-1 = "0.10"\n',
            "[dependencies]\nsha-1.workspace = true\n",
            '[workspace.dependencies]\nsha1_smol = "1"\n',
            '[dependencies.md4]\nversion = "0.10"\n',
            '[target.\'cfg(unix)\'.dependencies.sha-1]\nversion = "0.10"\n',
        ):
            with self.subTest(manifest):
                findings = check_crypto.check_manifest("crates/x/Cargo.toml", manifest)
                self.assertEqual(len(findings), 1, findings)
                self.assertIn("weak-hash dependency", findings[0])

    def test_a_weak_hash_is_refused_even_in_a_manifest_that_may_use_sha1(self) -> None:
        for listed in check_crypto.SHA1_MANIFESTS:
            with self.subTest(listed):
                findings = check_crypto.check_manifest(listed, '[dependencies]\nsha1_smol = "1"\n')
                self.assertEqual(
                    findings, [f"{listed}:2: weak-hash dependency (MD5, MD4 or SHA-1)"]
                )

    def test_sha1_is_refused_outside_the_listed_manifests(self) -> None:
        for manifest in (
            '[dependencies]\nsha1 = "0.11"\n',
            "[dependencies]\nsha1.workspace = true\n",
            '[dev-dependencies]\nSHA1 = { version = "0.11" }\n',
            '[target.\'cfg(unix)\'.dependencies.sha1]\nversion = "0.11"\n',
        ):
            with self.subTest(manifest):
                findings = check_crypto.check_manifest("crates/x/Cargo.toml", manifest)
                self.assertEqual(
                    [finding.split(": ", 1)[1] for finding in findings],
                    ["sha1 dependency outside SHA1_MANIFESTS of scripts/ci/check_crypto.py"],
                )

    def test_sha1_is_accepted_in_the_listed_manifests(self) -> None:
        manifest = '[dependencies]\nsha1 = "0.11"\n[dependencies.sha1]\nversion = "0.11"\n'
        for listed in check_crypto.SHA1_MANIFESTS:
            with self.subTest(listed):
                self.assertEqual(check_crypto.check_manifest(listed, manifest), [])

    def test_the_listed_manifests_have_reasons(self) -> None:
        self.assertEqual(sorted(check_crypto.SHA1_MANIFESTS), ["Cargo.toml", "crates/core/Cargo.toml"])
        for file, reason in check_crypto.SHA1_MANIFESTS.items():
            with self.subTest(file):
                self.assertGreater(len(reason), 20)

    def test_similar_names_are_not_sha1(self) -> None:
        manifest = '[dependencies]\nsha1x = "1"\nxsha1 = "1"\nsha2 = "1"\n'
        self.assertEqual(check_crypto.check_manifest("crates/x/Cargo.toml", manifest), [])

    def test_other_dependencies_pass(self) -> None:
        manifest = '[dependencies]\nsha2 = "0.11"\nmd5-lookalike-free = "1"\nargon2.workspace = true\n'
        self.assertEqual(check_crypto.check_manifest("Cargo.toml", manifest), [])


class RepositoryTest(unittest.TestCase):
    def write(self, root: Path, relative: str, text: str) -> None:
        path = root / relative
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_text(text, encoding="utf-8")

    def test_the_repository_is_clean(self) -> None:
        self.assertEqual(check_crypto.check(REPOSITORY), [])

    def test_a_stale_entry_and_new_hits_are_reported(self) -> None:
        with tempfile.TemporaryDirectory() as temp:
            root = Path(temp)
            self.write(root, PASSWORD, "fn list_key() { Sha256::digest(x) }\n")
            self.write(root, PRODUCT, FAILING["literal-key"])
            self.write(root, "target/debug/build.rs", FAILING["sha2"])
            self.write(root, "crates/x/Cargo.toml", '[dependencies]\nmd5 = "0.7"\n')
            listed = {
                (PASSWORD, "sha2"): check_crypto.Allowed(1, "the breached-list lookup key"),
                ("crates/gone.rs", "sha2"): check_crypto.Allowed(1, "a site that was removed"),
            }
            with only(listed):
                findings = check_crypto.check(root)
                with redirect_stdout(io.StringIO()) as out:
                    self.assertEqual(check_crypto.main(["check_crypto.py", str(root)]), 1)
        self.assertEqual(len(findings), 3, findings)
        self.assertTrue(findings[0].startswith(f"{PRODUCT}:1: literal-key"), findings)
        self.assertTrue(findings[1].startswith("crates/x/Cargo.toml:2: weak-hash"), findings)
        self.assertTrue(findings[2].startswith("crates/gone.rs: ALLOWLIST lists sha2"), findings)
        self.assertIn("check_crypto: 3 finding(s)", out.getvalue())

    def test_a_stale_sha1_manifest_and_an_unlisted_one_are_reported(self) -> None:
        with tempfile.TemporaryDirectory() as temp:
            root = Path(temp)
            self.write(root, "Cargo.toml", '[workspace.dependencies]\nsha1 = "0.11"\n')
            self.write(root, "crates/core/Cargo.toml", "[dependencies]\n")
            self.write(root, "crates/x/Cargo.toml", "[dependencies]\nsha1.workspace = true\n")
            with mock.patch.dict(check_crypto.ALLOWLIST, {}, clear=True):
                findings = check_crypto.check(root)
        self.assertEqual(
            findings,
            [
                "crates/x/Cargo.toml:2: sha1 dependency outside SHA1_MANIFESTS of "
                "scripts/ci/check_crypto.py",
                "crates/core/Cargo.toml: SHA1_MANIFESTS lists it "
                f"({check_crypto.SHA1_MANIFESTS['crates/core/Cargo.toml']}), but the manifest has no "
                "sha1 dependency any more; remove the entry",
            ],
        )

    def test_main_passes_on_a_clean_tree(self) -> None:
        with tempfile.TemporaryDirectory() as temp:
            root = Path(temp)
            self.write(root, PRODUCT, "fn f() {}\n")
            with only({}):
                with redirect_stdout(io.StringIO()) as out:
                    self.assertEqual(check_crypto.main(["check_crypto.py", str(root)]), 0)
        self.assertIn("product code clean (0 reviewed call sites)", out.getvalue())


class BracketTest(unittest.TestCase):
    def test_matching_returns_the_index_after_the_closing_bracket(self) -> None:
        self.assertEqual(check_crypto._matching("a{b}c", 1, "{", "}"), 4)
        self.assertEqual(check_crypto._matching("{a{b}c}d", 0, "{", "}"), 7)
        self.assertEqual(check_crypto._matching("#[x]", 1, "[", "]"), 4)

    def test_matching_starts_at_the_given_bracket(self) -> None:
        # The pair before the start index is not the one asked for.
        self.assertEqual(check_crypto._matching("{}{x}", 2, "{", "}"), 5)

    def test_matching_without_a_closing_bracket_returns_the_end(self) -> None:
        self.assertEqual(check_crypto._matching("a{b", 1, "{", "}"), 3)

    def test_a_cfg_test_module_declared_in_another_file_ends_at_the_semicolon(self) -> None:
        source = "#[cfg(test)]\nmod more;\nfn after() { Sha256::new(); }\n"
        findings = check_crypto.check_file(PRODUCT, source)
        self.assertEqual(len(findings), 1, findings)
        self.assertTrue(findings[0].startswith(f"{PRODUCT}:3: sha2"), findings)

    def test_attributes_after_cfg_test_are_skipped_up_to_their_own_bracket(self) -> None:
        source = '#[cfg(test)]\n#[path = "a]b"]\nmod more;\nfn after() { Sha256::new(); }\n'
        # The `]` inside the string would end the attribute early if the scan started elsewhere;
        # either way the module line is test code and `after` is product code.
        findings = check_crypto.check_file(PRODUCT, source)
        self.assertEqual(len(findings), 1, findings)
        self.assertTrue(findings[0].startswith(f"{PRODUCT}:4: sha2"), findings)


class LineNumberTest(unittest.TestCase):
    def test_a_hit_after_a_leading_blank_line_is_on_line_two(self) -> None:
        self.assertEqual(check_crypto.hits("\nfn f() { Sha256::new(); }"), {"sha2": [2]})

    def test_every_hit_has_its_own_line(self) -> None:
        source = "fn a() { Sha256::new(); }\n\nfn b() { Md5::new(); }\nfn c() { Sha512::new(); }\n"
        self.assertEqual(check_crypto.hits(source), {"sha2": [1, 4], "weak-hash": [3]})
        self.assertEqual(check_crypto.hits("fn a() {}\nfn b() { Sha1::new(); }\n"), {"sha1": [2]})
        # Every ring constant is one hit, however many words the name has.
        self.assertEqual(
            check_crypto.hits(
                "fn a() { SHA1_FOR_LEGACY_USE_ONLY; }\n"
                "fn b() { HMAC_SHA1_FOR_LEGACY_USE_ONLY; RSA_PKCS1_1024_8192_SHA1_FOR_LEGACY_USE_ONLY; }\n"
                "fn c() { PBKDF2_HMAC_SHA1; }\n"
            ),
            {"sha1": [1, 2, 2, 3]},
        )

    def test_manifest_lines_are_counted_from_the_first_character(self) -> None:
        self.assertEqual(
            check_crypto.check_manifest("c/Cargo.toml", '\nmd5 = "1"\n\n[dev-dependencies]\nsha-1 = "1"\n'),
            [
                "c/Cargo.toml:2: weak-hash dependency (MD5, MD4 or SHA-1)",
                "c/Cargo.toml:5: weak-hash dependency (MD5, MD4 or SHA-1)",
            ],
        )

    def test_a_manifest_table_is_reported_on_its_header_line(self) -> None:
        self.assertEqual(
            check_crypto.check_manifest("c/Cargo.toml", '\n\n[dependencies.md4]\nversion = "1"\n[dependencies]\nsha-1 = "1"\n'),
            [
                "c/Cargo.toml:3: weak-hash dependency (MD5, MD4 or SHA-1)",
                "c/Cargo.toml:6: weak-hash dependency (MD5, MD4 or SHA-1)",
            ],
        )


class MessageTest(unittest.TestCase):
    def test_a_sha1_manifest_finding_is_complete(self) -> None:
        self.assertEqual(
            check_crypto.check_manifest("c/Cargo.toml", '\n[dependencies]\nsha1 = "1"\n'),
            ["c/Cargo.toml:3: sha1 dependency outside SHA1_MANIFESTS of scripts/ci/check_crypto.py"],
        )

    def test_an_unlisted_hit_is_reported_with_the_fix(self) -> None:
        self.assertEqual(
            check_crypto.check_file(PRODUCT, "\n" + FAILING["sha2"]),
            [
                f"{PRODUCT}:2: sha2 in product code; review it and list the call site in "
                "ALLOWLIST of scripts/ci/check_crypto.py with its reason"
            ],
        )

    def test_a_wrong_count_names_the_first_hit_and_both_counts(self) -> None:
        source = "fn a() { Sha256::new(); }\nfn b() {}\nfn c() { Sha256::digest(x); }\n"
        self.assertEqual(
            check_crypto.check_file(PASSWORD, source),
            [
                f"{PASSWORD}:1: sha2 has 2 hit(s), ALLOWLIST expects 1 "
                f"({check_crypto.ALLOWLIST[(PASSWORD, 'sha2')].reason}); "
                "review the new one and update the entry"
            ],
        )

    def test_a_stale_entry_is_reported_with_its_reason(self) -> None:
        with tempfile.TemporaryDirectory() as temp:
            root = Path(temp)
            listed = {("crates/gone.rs", "sha2"): check_crypto.Allowed(1, "a site that was removed")}
            with only(listed):
                findings = check_crypto.check(root)
        self.assertEqual(
            findings,
            [
                "crates/gone.rs: ALLOWLIST lists sha2 (a site that was removed), but the file has no such "
                "hit any more; remove the entry"
            ],
        )

    def test_main_prints_every_finding_and_the_count(self) -> None:
        with tempfile.TemporaryDirectory() as temp:
            root = Path(temp)
            path = root / PRODUCT
            path.parent.mkdir(parents=True)
            path.write_text("fn f() { Md5::new(); }\n", encoding="utf-8")
            with only({}):
                with redirect_stdout(io.StringIO()) as out:
                    code = check_crypto.main(["check_crypto.py", str(root)])
        self.assertEqual(code, 1)
        self.assertEqual(
            out.getvalue(),
            f"{PRODUCT}:1: weak-hash in product code; review it and list the call site in "
            "ALLOWLIST of scripts/ci/check_crypto.py with its reason\n"
            "check_crypto: 1 finding(s)\n",
        )


class RootTest(unittest.TestCase):
    def run_main(self, argv: list[str]) -> list[Path]:
        roots: list[Path] = []

        def fake_check(root: Path) -> list[str]:
            roots.append(root)
            return []

        with mock.patch.object(check_crypto, "check", fake_check), redirect_stdout(io.StringIO()):
            self.assertEqual(check_crypto.main(argv), 0)
        return roots

    def test_without_an_argument_the_repository_is_checked(self) -> None:
        self.assertEqual(self.run_main(["check_crypto.py"]), [REPOSITORY])

    def test_an_argument_names_the_root(self) -> None:
        self.assertEqual(self.run_main(["check_crypto.py", "somewhere"]), [Path("somewhere")])


class EncodingTest(unittest.TestCase):
    def test_sources_and_manifests_are_read_as_utf8(self) -> None:
        with tempfile.TemporaryDirectory() as temp:
            root = Path(temp)
            for relative, text in ((PRODUCT, "fn f() {}\n"), ("crates/app/Cargo.toml", "[package]\n")):
                path = root / relative
                path.parent.mkdir(parents=True, exist_ok=True)
                path.write_text(text, encoding="utf-8")
            real = Path.read_text
            seen: list[object] = []

            def spy(path: Path, *args: object, **kwargs: object) -> str:
                seen.append(kwargs.get("encoding"))
                return real(path, *args, **kwargs)

            with mock.patch.object(Path, "read_text", spy), only({}):
                self.assertEqual(check_crypto.check(root), [])
        self.assertEqual(seen, ["utf-8", "utf-8"])


class DenyTomlTest(unittest.TestCase):
    """`deny.toml` closes the gap of the manifest scan: a renamed dependency (#284)."""

    @staticmethod
    def bans() -> dict[str, dict[str, object]]:
        deny = tomllib.loads((REPOSITORY / "deny.toml").read_text(encoding="utf-8"))["bans"]["deny"]
        return {entry["crate"]: entry for entry in deny}

    def test_every_weak_hash_crate_is_banned_without_a_way_in(self) -> None:
        # `md5` has one way in, unused below the WebAuthn library; the next test closes that way.
        bans = self.bans()
        for name in check_crypto.WEAK_NAMES.split("|"):
            with self.subTest(name):
                self.assertIn(name, bans)
                self.assertEqual(bans[name].get("wrappers"), ["crypto-glue"] if name == "md5" else None)
                self.assertTrue(bans[name]["reason"])

    def test_the_way_in_of_the_webauthn_library_is_open_for_nothing_else(self) -> None:
        # ADR 0034: whatever may bring a weak hash comes in only below the one before it,
        # and the last one is our crate that checks passkeys.
        bans = self.bans()
        for name, wrappers in {
            "x509-cert": ["crypto-glue"],
            "crypto-glue": ["webauthn-rs-core", "webauthn-attestation-ca"],
            "webauthn-attestation-ca": ["webauthn-rs-core"],
            "webauthn-rs-core": ["stuffcloud-passkey"],
        }.items():
            with self.subTest(name):
                self.assertEqual(bans[name]["wrappers"], wrappers)
                self.assertIn("ADR 0034", str(bans[name]["reason"]))
        for name in ("md5", check_crypto.SHA1_NAMES):
            self.assertIn("ADR 0034", str(bans[name]["reason"]))

    def test_sha1_is_banned_except_below_the_crate_that_computes_totp(self) -> None:
        entry = self.bans()[check_crypto.SHA1_NAMES]
        manifest = tomllib.loads((REPOSITORY / "crates/core/Cargo.toml").read_text(encoding="utf-8"))
        self.assertIn("crates/core/Cargo.toml", check_crypto.SHA1_MANIFESTS)
        # The two others are third-party crates below the WebAuthn library, see above.
        self.assertEqual(entry["wrappers"], [manifest["package"]["name"], "crypto-glue", "x509-cert"])
        self.assertTrue(entry["reason"])

    def test_only_the_manifests_of_the_wrapper_and_the_workspace_may_name_sha1(self) -> None:
        # The deny entry lists crates, the gate lists manifests: they name the same one crate of
        # ours and the workspace manifest that declares the version.
        self.assertEqual(sorted(check_crypto.SHA1_MANIFESTS), ["Cargo.toml", "crates/core/Cargo.toml"])


if __name__ == "__main__":
    unittest.main()
