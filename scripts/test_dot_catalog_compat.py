"""The Mac user's manual helper deliberately recognizes 3 reviewed server profiles,
but never dispatches the additional human-Owner external closure command."""
import copy
import importlib.util
import json
from pathlib import Path
import tempfile
import unittest
from unittest.mock import patch

ROOT=Path(__file__).resolve().parents[1]
spec=importlib.util.spec_from_file_location("dot_build",ROOT/"ops/dot-mcp/build.py")
build=importlib.util.module_from_spec(spec)
spec.loader.exec_module(build)

class DotCatalogCompatibility(unittest.TestCase):
    def test_exact_three_profiles_and_client_scope(self):
        old,core,new=build.catalogs()
        self.assertEqual((len(old),len(core),len(new)),(41,41,42))
        self.assertEqual(sum(v["read"] for v in core.values()),16)
        self.assertEqual(set(old),set(core))
        self.assertEqual(set(new)-set(core),{build.OWNER_EXTENSION})
        self.assertNotIn(build.OWNER_EXTENSION,core)
        self.assertTrue(new[build.OWNER_EXTENSION]["destructive"])
        self.assertFalse(new[build.OWNER_EXTENSION]["read"])
        policy="co_partner_project_policy_update"
        self.assertEqual(set(core[policy]["properties"])-set(old[policy]["properties"]),{"migrate_run"})
        self.assertNotIn("migrate_run",core[policy]["required"])
        self.assertTrue(all(old[n]==core[n] for n in old if n!=policy))
        self.assertTrue(all(core[n]==new[n] for n in core))

    def test_unreviewed_catalog_drift_fails_closed(self):
        source=json.loads(build.SNAP.read_text())
        for change in ("unknown","removed","read","risk","property","required","closure"):
            with self.subTest(change=change),tempfile.TemporaryDirectory() as tmp:
                tools=copy.deepcopy(source)
                first=next(t for t in tools if t["name"]=="co_partner_requirement_create")
                if change=="unknown": tools[-1]["name"]="unreviewed_tool"
                elif change=="removed": tools.remove(first)
                elif change=="read": first["annotations"]["readOnlyHint"]=True
                elif change=="risk": first["annotations"]["destructiveHint"]=not first["annotations"]["destructiveHint"]
                elif change=="property": first["inputSchema"]["properties"]["unknown"]={"type":"string"}
                elif change=="required": first["inputSchema"]["required"].remove("idempotency_key")
                elif change=="closure": next(t for t in tools if t["name"]==build.OWNER_EXTENSION)["annotations"]["destructiveHint"]=False
                snap=Path(tmp)/"tools.json";snap.write_text(json.dumps(tools))
                with patch.object(build,"SNAP",snap),self.assertRaises(ValueError):
                    build.catalogs()

if __name__=="__main__":
    unittest.main()
