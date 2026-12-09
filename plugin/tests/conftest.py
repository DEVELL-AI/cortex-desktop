"""Fixtures dos testes do plugin 'Computador local'.

Carrega o plugin do mesmo jeito que o Cortex (spec_from_file_location com submodule_search_locations), para os
imports relativos funcionarem e para os testes pegarem o mesmo caminho de carga da produção.
"""
import importlib
import importlib.util
import sys
from pathlib import Path

import pytest

PLUGIN_DIR = Path(__file__).resolve().parents[1] / "computador-local"
PKG = "javis_plugin_test_computador_local"


def _load_package():
    if PKG in sys.modules:
        return sys.modules[PKG]
    spec = importlib.util.spec_from_file_location(PKG, str(PLUGIN_DIR / "plugin.py"))
    spec.submodule_search_locations = [str(PLUGIN_DIR)]
    module = importlib.util.module_from_spec(spec)
    sys.modules[PKG] = module
    spec.loader.exec_module(module)
    return module


@pytest.fixture(scope="session")
def plugin():
    return _load_package()


@pytest.fixture(scope="session")
def P(plugin):
    return importlib.import_module(PKG + ".protocol")


@pytest.fixture(scope="session")
def pairing_mod(plugin):
    return importlib.import_module(PKG + ".pairing")


@pytest.fixture(scope="session")
def hub_mod(plugin):
    return importlib.import_module(PKG + ".hub")


@pytest.fixture
def schema_validator():
    """Validador do schema do protocolo; pula o teste se o jsonschema ou o schema não estiverem à mão."""
    jsonschema = pytest.importorskip("jsonschema")
    candidates = [PLUGIN_DIR.parents[1] / "protocol" / "schema.json",
                  PLUGIN_DIR.parents[1] / "desktop-protocol-rascunho" / "schema.json",
                  PLUGIN_DIR.parents[2] / "reports" / "desktop-protocol-rascunho" / "schema.json"]
    for p in candidates:
        if p.is_file():
            import json
            schema = json.loads(p.read_text(encoding="utf-8"))
            return jsonschema.Draft202012Validator(schema)
    pytest.skip("schema.json do protocolo não encontrado")
