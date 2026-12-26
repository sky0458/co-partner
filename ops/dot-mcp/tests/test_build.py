"""Build inputs are public, reviewed and bound to one credential origin."""
import hashlib, importlib.util, json, tempfile, unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
spec = importlib.util.spec_from_file_location("dot_build", ROOT / "build.py")
module = importlib.util.module_from_spec(spec)
spec.loader.exec_module(module)

class BuildTests(unittest.TestCase):
    def test_catalog_is_reviewed(self):
        c = module.catalog()
        self.assertEqual((len(c), sum(t["read"] for t in c.values())), (41, 16))
        self.assertIn("idempotency_key", c["co_partner_project_register"]["required"])

    def test_profiles_are_origin_bound(self):
        a=module.profile("https://one.invalid:8443","fixture-dot")
        b=module.profile("https://two.invalid:8443","fixture-dot")
        self.assertNotEqual(a[2], b[2])
        for bad in ("http://one.invalid", "https://one.invalid/u", "https://a@one.invalid", "https://one.invalid?x", "https://one.invalid#frag", "https://one.invalid:bad", "https://one.invalid\\evil"):
            with self.subTest(bad=bad),self.assertRaises(ValueError): module.profile(bad,"fixture-dot")

    def test_migration_reads_literals_only(self):
        with tempfile.TemporaryDirectory() as td:
            p=Path(td)/"old.swift"
            p.write_text('let issuer = "https://one.invalid:8443"\nlet clientID = "fixture-dot"\nlet keyService = "CoPartner.native-oauth.fixture-dot"\n')
            self.assertEqual(module.verified_legacy(p,hashlib.sha256(p.read_bytes()).hexdigest()),("https://one.invalid:8443","fixture-dot","CoPartner.native-oauth.fixture-dot"))
            p.write_text(p.read_text()+'let issuer = "https://other.invalid"\n')
            with self.assertRaises(ValueError):module.verified_legacy(p,hashlib.sha256(p.read_bytes()).hexdigest())

    def test_legacy_pin_uses_exactly_one_snapshot(self):
        good=b'let issuer = "https://one.invalid"\nlet clientID = "fixture-dot"\nlet keyService = "CoPartner.native-oauth.fixture-dot"\n'
        class ChangingFile:
            reads=0
            def read_bytes(self):
                self.reads+=1
                return good if self.reads==1 else good.replace(b"one.invalid",b"two.invalid")
        f=ChangingFile()
        self.assertEqual(module.verified_legacy(f,hashlib.sha256(good).hexdigest())[0],"https://one.invalid")
        self.assertEqual(f.reads,1)
        with self.assertRaises(ValueError):module.verified_legacy(ChangingFile(),"0"*64)
