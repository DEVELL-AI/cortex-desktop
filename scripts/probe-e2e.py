"""Sonda local do protocolo do plugin Computador local.

Executa o mesmo caminho de registro, pareamento, requests, respostas, pausa,
retomada e log usado pelo plugin, sem depender de um Cortex externo.
"""

from __future__ import annotations

import asyncio
import importlib.util
import json
import os
import sys
import tempfile
from contextlib import AsyncExitStack
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
PLUGIN_DIR = ROOT / "plugin"
sys.path.insert(0, str(PLUGIN_DIR))
sys.path.insert(0, str(PLUGIN_DIR / "tests"))

os.environ["CORTEX_DESKTOP_PORT"] = "0"
os.environ["CORTEX_DESKTOP_HOST"] = "127.0.0.1"


class Context:
    def __init__(self) -> None:
        self.data_dir = Path(tempfile.mkdtemp(prefix="cdd-probe-"))
        self.tools = {}
        self.routes = {}
        self.unload = []

    def register_tool(self, name, description, handler, **metadata):
        self.tools[name] = {"handler": handler, **metadata}

    def register_http(self, path, handler, methods=("GET",), **_metadata):
        self.routes[path] = (handler, tuple(methods))

    def on_unload(self, fn):
        self.unload.append(fn)


def load_plugin():
    package = "javis_plugin_probe_computador_local"
    path = PLUGIN_DIR / "computador-local" / "plugin.py"
    spec = importlib.util.spec_from_file_location(package, path)
    spec.submodule_search_locations = [str(path.parent)]
    module = importlib.util.module_from_spec(spec)
    sys.modules[package] = module
    spec.loader.exec_module(module)
    return module


async def main_async(plugin, context, hub, pair):
    import appsim

    async with AsyncExitStack() as stack:
        ws = await appsim.open_ws(stack, hub.port)
        await appsim.hello_code(ws, pair["code"])
        welcome = await appsim.recv(ws)

        async def call(name, wire_tool, params, response):
            task = asyncio.create_task(context.tools[name]["handler"](params, context))
            request = await appsim.recv_request(ws)
            assert request["payload"]["tool"] == wire_tool, request
            await appsim.send(ws, "response", appsim.ok_response(wire_tool, response), id_=request["id"])
            return await asyncio.wait_for(task, 10)

        results = {
            "desktop_app_list": await call(
                "desktop_app_list", "app_list", {},
                {"installed": [{"name": "Finder", "allowed": True}], "running": []}),
            "desktop_app_open": await call(
                "desktop_app_open", "app_open", {"name": "Finder"},
                {"name": "Finder", "opened": True, "verified": True}),
            "desktop_app_close": await call(
                "desktop_app_close", "app_close", {"name": "Finder"},
                {"name": "Finder", "closed": True, "forced": False}),
            "local_file_read": await call(
                "local_file_read", "file_read", {"path": "/Users/test/Documents/probe.txt"},
                {"path": "/Users/test/Documents/probe.txt", "encoding": "utf8", "size": 4,
                 "content": "teste", "truncated": False}),
            "local_file_write": await call(
                "local_file_write", "file_write", {"path": "/Users/test/Documents/probe-out.txt", "content": "ok"},
                {"path": "/Users/test/Documents/probe-out.txt", "bytes_written": 2, "created": True}),
            "local_file_list": await call(
                "local_file_list", "file_list", {"path": "/Users/test/Documents"},
                {"path": "/Users/test/Documents", "entries": [{"name": "probe.txt", "kind": "file"}],
                 "truncated": False}),
        }

        await appsim.send(ws, "event", {"name": "pause_changed", "paused": True})
        await appsim.wait_for(lambda: plugin._route_status(None, context).get("paused") is True)
        paused = await asyncio.wait_for(
            context.tools["desktop_app_list"]["handler"]({}, context), 10)
        assert "paus" in paused.lower()
        try:
            await appsim.recv(ws, timeout=0.2)
        except asyncio.TimeoutError:
            pass
        else:
            raise AssertionError("nenhum request deveria sair enquanto pausado")

        await appsim.send(ws, "event", {"name": "pause_changed", "paused": False})
        await appsim.wait_for(lambda: plugin._route_status(None, context).get("paused") is False)
        resumed = await call("desktop_app_list", "app_list", {}, {"installed": [], "running": []})

    log_entries = plugin._route_log(None, context).get("entries", [])
    assert welcome["type"] == "welcome"
    assert resumed
    assert log_entries
    return {"welcome": welcome["type"], "tools": sorted(results), "paused": paused,
            "resumed": bool(resumed), "log_entries": len(log_entries)}


def main() -> None:
    import types

    plugin = load_plugin()
    sys.modules["turn_context"] = types.SimpleNamespace(current=lambda: {
        "kenh": "dashboard", "sender_id": "owner", "chat_type": "private", "chat_id": "1", "la_chu": True,
    })
    context = Context()
    plugin.register(context)
    pair = context.routes["pair"][0](None, context)
    hub = plugin._hub()
    result = asyncio.run(main_async(plugin, context, hub, pair))
    result["pair"] = bool(pair.get("ok") and pair.get("code"))
    print(json.dumps(result, ensure_ascii=False, indent=2))
    if context.unload:
        context.unload[0]()


if __name__ == "__main__":
    main()
