"""Exercise the actual Rust checks on small modules, including compile failures."""
import subprocess
import tempfile
import unittest
from pathlib import Path
from unittest.mock import patch

import architecture_gate as gate


class ArchitectureGateTests(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        root = Path(tmp.name)
        override = patch.object(gate, "ROOT", root)
        override.start()
        self.addCleanup(override.stop)
        self.src = root / "src"
        self.out = root / "out"
        self.out.mkdir()
        for layer in gate.EDGES:
            path = self.src / layer
            path.mkdir(parents=True)
            if layer in ("domain", "service"):
                (path / "mod.rs").write_text(
                    "//! Components\nmod a;\npub use a::A;\nmod b;\npub use b::B;\n")
                (path / "a.rs").write_text("pub struct A;\n")
                (path / "b.rs").write_text("pub struct B;\n")
            else:
                (path / "mod.rs").write_text("pub struct Marker;\n")

    def add(self, name, source):
        with (self.src / name).open("a") as file:
            file.write(source)

    def reject(self, name, code, expected, args=()):
        self.add(name, code)
        with self.assertRaisesRegex(SystemExit, "failure in " + expected + r"\b") as error:
            gate.compile_boundaries("rustc", args, self.out)
        self.assertIn(name, str(error.exception))

    def test_adjacent_layers_and_contracts_allowed(self):
        self.add("repository/mod.rs", "use crate::contracts::Marker as Data;")
        (self.src / "domain/a").mkdir()
        (self.src / "domain/a/nested.rs").write_text("pub fn helper() {}")
        self.add("domain/a.rs", "use crate::{repository, manager}; mod nested;")
        self.add("service/a.rs", """
            mod helper { pub fn go(_: crate::domain::A, _: crate::domain::B) {} }
            fn run() { helper::go(crate::domain::A, crate::domain::B); }
        """)
        self.add("controller/mod.rs", "use crate::{service::A, contracts};")
        gate.compile_boundaries("rustc", [], self.out)
        self.assertTrue((self.out / "checked").exists())

    def test_controller_skipping_service_rejected(self):
        self.reject("controller/mod.rs", "pub use crate::domain::A as Api;", "controller")

    def test_service_storage_alias_rejected(self):
        self.reject("service/a.rs", "use crate::repository as db;", "service")

    def test_service_manager_path_rejected(self):
        self.reject("service/b.rs", "fn run() { let _ = crate::manager::Marker; }", "service")

    def test_reverse_dependency_rejected(self):
        self.reject("domain/a.rs", "use crate::service::A as S;", "domain")

    def test_domain_sibling_method_rejected(self):
        self.add("domain/b.rs", "impl B { pub fn invoke(&self) {} }")
        self.reject("domain/a.rs", "fn run() { super::B.invoke(); }", "domain_a")

    def test_service_sibling_in_macro_rejected(self):
        self.reject("service/a.rs", """
            macro_rules! other { () => { crate::service::B } }
            fn run() { let _ = other!(); }
        """, "service_a")

    def test_contract_cannot_depend_on_business(self):
        self.reject("contracts/mod.rs", "use crate::domain::A;", "contracts")

    def test_contract_cannot_import_runtime(self):
        # Supply a real available extern so removing the filter would make this compile.
        lib = self.out / "libtokio.rmeta"
        subprocess.run(["rustc", "--crate-type=lib", "--crate-name=tokio", "--emit=metadata",
                        "-o", lib, "-"], input="pub mod runtime { pub struct Runtime; }",
                       text=True, check=True)
        self.reject("contracts/mod.rs", "use tokio::runtime::Runtime;", "contracts",
                    ["--extern", f"tokio={lib}"])

    def test_repository_cannot_call_manager(self):
        self.reject("repository/mod.rs", "use crate::manager;", "repository")

    def test_manager_cannot_call_repository(self):
        self.reject("manager/mod.rs", "use crate::repository;", "manager")

    def test_composition_root_cannot_be_used_by_business(self):
        self.reject("service/a.rs", "use crate::bootstrap;", "service")

    def test_unknown_local_dependency_rejected(self):
        self.assertTrue(gate.source_errors(["co-partner"], {"lib"}, [{"path": "./other"}]))

    def test_multiple_packages_rejected(self):
        self.assertTrue(gate.source_errors(["co-partner", "other"], {"lib"}, []))

    def test_missing_layer_rejected(self):
        roots = {"main", "lib", "bootstrap", *gate.EDGES}
        self.assertEqual([], gate.source_errors(["co-partner"], roots, []))
        self.assertTrue(gate.source_errors(["co-partner"], roots | {"extra"}, []))

    def test_unclassified_component_rejected(self):
        self.add("service/mod.rs", "pub mod other;\n")
        with self.assertRaises(ValueError):
            list(gate.isolated_components("service"))


if __name__ == "__main__":
    unittest.main()
