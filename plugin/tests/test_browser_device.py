"""Dispositivo kind=browser (extensão conectada direto ao servidor): aceite, capacidades, roteamento, revogação."""
import asyncio
from contextlib import AsyncExitStack

import pytest
from websockets.exceptions import ConnectionClosed, InvalidStatus

from appsim import DEVICE, err_response, hello_code, hello_token, ok_response, open_ws, recv, recv_request, send

EXT_ORIGIN = "chrome-extension://abcdefghijklmnopabcdefghijklmnop"
BROWSER_DEVICE = {"name": "Chrome no Linux", "os": "linux", "app_version": "0.2.0", "locale": "pt-BR"}
BROWSER_TOOLS = ["browser_tabs", "browser_read", "browser_click", "browser_type", "browser_scroll",
                 "browser_navigate", "browser_open", "browser_screenshot", "browser_close"]


def run(coro, timeout=30):
    return asyncio.run(asyncio.wait_for(coro, timeout))


@pytest.fixture
def make_hub(hub_mod, pairing_mod, tmp_path):
    hubs = []

    def factory(**kw):
        store = pairing_mod.PairingStore(tmp_path / f"pairing{len(hubs)}.json")
        hub = hub_mod.DeviceHub(store, **kw)
        port = hub.start("127.0.0.1", 0)
        hubs.append(hub)
        return hub, port

    yield factory
    for h in hubs:
        h.stop()


async def hello_browser(ws, auth, capabilities=BROWSER_TOOLS, kind="browser", device=None):
    payload = {"auth": auth, "device": device or BROWSER_DEVICE, "paused": False}
    if kind is not None:
        payload["kind"] = kind
    if capabilities is not None:
        payload["capabilities"] = capabilities
    await send(ws, "hello", payload)


async def pair_browser(stack, hub, port, capabilities=BROWSER_TOOLS):
    code = hub.store.issue_code()["code"]
    ws = await open_ws(stack, port, origin=EXT_ORIGIN)
    await hello_browser(ws, {"method": "pairing_code", "code": code}, capabilities)
    welcome = await recv(ws)
    assert welcome["type"] == "welcome", welcome
    return ws, welcome


async def pair_app(stack, hub, port):
    code = hub.store.issue_code()["code"]
    ws = await open_ws(stack, port)
    await hello_code(ws, code)
    welcome = await recv(ws)
    assert welcome["type"] == "welcome", welcome
    return ws, welcome


async def serve_one(ws, result_or_error, tool):
    """Atende UM request e devolve a mensagem recebida."""
    req = await recv_request(ws)
    payload = result_or_error if "ok" in result_or_error else ok_response(tool, result_or_error)
    await send(ws, "response", payload, req["id"])
    return req


# ---------- aceite e capacidades ----------
def test_accepts_browser_device_and_echoes_kind(make_hub, P):
    hub, port = make_hub()

    async def scenario():
        async with AsyncExitStack() as stack:
            ws, welcome = await pair_browser(stack, hub, port)
            assert welcome["payload"]["kind"] == "browser"
            assert P.TOKEN_RE.match(welcome["payload"]["token"])
            st = hub.status()
            assert st["devices"]["browser"]["connected"] and st["devices"]["browser"]["paired"]
            assert not st["devices"]["desktop"]["paired"]
            assert st["devices"]["browser"]["device"]["kind"] == "browser"
    run(scenario())


def test_browser_device_must_not_declare_non_browser_tools(make_hub):
    hub, port = make_hub()

    async def scenario():
        async with AsyncExitStack() as stack:
            code = hub.store.issue_code()["code"]
            ws = await open_ws(stack, port, origin=EXT_ORIGIN)
            await hello_browser(ws, {"method": "pairing_code", "code": code}, ["browser_tabs", "terminal"])
            msg = await recv(ws)
            assert msg["type"] == "error" and msg["payload"]["code"] == "bad_frame"
            assert not hub.status()["devices"]["browser"]["paired"]   # o código não foi gasto
    run(scenario())


def test_extension_origin_cannot_be_desktop_and_web_origin_is_refused(make_hub):
    hub, port = make_hub()

    async def scenario():
        async with AsyncExitStack() as stack:
            code = hub.store.issue_code()["code"]
            ws = await open_ws(stack, port, origin=EXT_ORIGIN)
            await hello_browser(ws, {"method": "pairing_code", "code": code}, None, kind=None, device=DEVICE)
            msg = await recv(ws)
            assert msg["type"] == "error" and msg["payload"]["code"] == "bad_frame"
            with pytest.raises(InvalidStatus) as exc:
                await open_ws(stack, port, origin="https://evil.example")
            assert exc.value.response.status_code == 403
    run(scenario())


def test_hello_without_kind_is_backward_compatible_desktop(make_hub, P):
    hub, port = make_hub()

    async def scenario():
        async with AsyncExitStack() as stack:
            ws, welcome = await pair_app(stack, hub, port)
            assert "kind" not in welcome["payload"]          # app antigo não vê campo novo
            st = hub.status()
            assert st["connected"] and st["paired"] and st["devices"]["desktop"]["connected"]
            call = asyncio.create_task(hub.call("file_read", {"path": "/x", "encoding": "utf8", "max_bytes": 10}))
            req = await recv_request(ws)
            assert req["payload"]["tool"] == "file_read"
            await send(ws, "response", ok_response("file_read", {"content": "oi", "size": 2, "truncated": False}), req["id"])
            assert (await call)["ok"] is True
    run(scenario())


# ---------- roteamento ----------
def test_browser_tool_goes_to_extension_when_no_app(make_hub):
    hub, port = make_hub()

    async def scenario():
        async with AsyncExitStack() as stack:
            ws, _ = await pair_browser(stack, hub, port)
            assert hub.route_for("browser_tabs") == "extension"
            call = asyncio.create_task(hub.call("browser_tabs", {}))
            req = await serve_one(ws, {"tabs": []}, "browser_tabs")
            assert req["payload"]["tool"] == "browser_tabs"
            assert (await call)["result"] == {"tabs": []}
    run(scenario())


def test_unsupported_tool_is_rejected_by_hub_and_never_sent(make_hub, hub_mod):
    hub, port = make_hub()

    async def scenario():
        async with AsyncExitStack() as stack:
            ws, _ = await pair_browser(stack, hub, port)
            assert hub.route_for("terminal") == "none"
            for tool in ("terminal", "file_read", "app_open"):
                with pytest.raises(hub_mod.HubError) as exc:
                    await hub.call(tool, {})
                assert exc.value.code == "unsupported_by_device"
            with pytest.raises(asyncio.TimeoutError):          # nada chegou ao dispositivo
                await asyncio.wait_for(ws.recv(), 0.5)
    run(scenario())


def test_app_has_precedence_for_browser_tools(make_hub):
    hub, port = make_hub()

    async def scenario():
        async with AsyncExitStack() as stack:
            app, _ = await pair_app(stack, hub, port)
            ext, _ = await pair_browser(stack, hub, port)
            assert hub.route_for("browser_tabs") == "app"
            assert hub.route_for("file_read") == "app"
            call = asyncio.create_task(hub.call("browser_tabs", {}))
            await serve_one(app, {"tabs": []}, "browser_tabs")
            assert (await call)["ok"] is True
            with pytest.raises(asyncio.TimeoutError):          # a extensão não foi acionada
                await asyncio.wait_for(ext.recv(), 0.5)
    run(scenario())


def test_falls_back_to_extension_when_app_says_browser_not_connected(make_hub):
    hub, port = make_hub()

    async def scenario():
        async with AsyncExitStack() as stack:
            app, _ = await pair_app(stack, hub, port)
            ext, _ = await pair_browser(stack, hub, port)
            call = asyncio.create_task(hub.call("browser_tabs", {}))
            await serve_one(app, err_response("browser_not_connected", "extensão do app desligada"), "browser_tabs")
            await serve_one(ext, {"tabs": [{"tab_id": 1}]}, "browser_tabs")
            res = await call
            assert res["ok"] and res["result"]["tabs"][0]["tab_id"] == 1
    run(scenario())


def test_paused_app_does_not_fall_back_to_extension(make_hub):
    hub, port = make_hub()

    async def scenario():
        async with AsyncExitStack() as stack:
            app, _ = await pair_app(stack, hub, port)
            ext, _ = await pair_browser(stack, hub, port)
            call = asyncio.create_task(hub.call("browser_tabs", {}))
            await serve_one(app, err_response("paused", "pausado"), "browser_tabs")
            res = await call
            assert not res["ok"] and res["error"]["code"] == "paused"
            with pytest.raises(asyncio.TimeoutError):
                await asyncio.wait_for(ext.recv(), 0.5)
    run(scenario())


def test_non_browser_tool_without_app_is_not_sent_to_extension(make_hub, hub_mod):
    hub, port = make_hub()

    async def scenario():
        async with AsyncExitStack() as stack:
            await pair_browser(stack, hub, port)
            with pytest.raises(hub_mod.HubError) as exc:
                await hub.call("file_list", {"path": "/"})
            assert exc.value.code == "unsupported_by_device"
    run(scenario())


# ---------- screenshot ----------
def test_screenshot_within_limits_is_accepted_and_oversized_is_rejected(make_hub, hub_mod, P):
    hub, port = make_hub()

    async def scenario():
        async with AsyncExitStack() as stack:
            ws, _ = await pair_browser(stack, hub, port)
            call = asyncio.create_task(hub.call("browser_screenshot", {"tab_id": 1}))
            await serve_one(ws, {"tab_id": 1, "mime": "image/jpeg", "data_base64": "AAAA", "width": 2, "height": 2}, "browser_screenshot")
            assert (await call)["ok"] is True
            call = asyncio.create_task(hub.call("browser_screenshot", {"tab_id": 1}))
            big = {"tab_id": 1, "mime": "image/jpeg", "data_base64": "A" * (P.MAX_SCREENSHOT_B64 + 1), "width": 2, "height": 2}
            await serve_one(ws, big, "browser_screenshot")
            with pytest.raises(hub_mod.HubError) as exc:
                await call
            assert exc.value.code == "bad_response"
            call = asyncio.create_task(hub.call("browser_screenshot", {"tab_id": 1}))
            await serve_one(ws, {"tab_id": 1, "mime": "image/svg+xml", "data_base64": "AAAA"}, "browser_screenshot")
            with pytest.raises(hub_mod.HubError):
                await call
    run(scenario())


# ---------- revogação e reconexão ----------
def test_revoke_browser_kicks_only_the_browser_and_blocks_token(make_hub):
    hub, port = make_hub()

    async def scenario():
        async with AsyncExitStack() as stack:
            app, _ = await pair_app(stack, hub, port)
            ext, welcome = await pair_browser(stack, hub, port)
            token = welcome["payload"]["token"]
            assert hub.revoke("browser")
            msg = await recv(ext)
            assert msg["type"] == "revoked"
            with pytest.raises(ConnectionClosed) as exc:
                await recv(ext)
            assert exc.value.rcvd.code == 4001
            st = hub.status()
            assert st["devices"]["desktop"]["connected"] and not st["devices"]["browser"]["paired"]
            ws2 = await open_ws(stack, port, origin=EXT_ORIGIN)
            await hello_browser(ws2, {"method": "token", "token": token})
            err = await recv(ws2)
            assert err["type"] == "error" and err["payload"]["code"] in ("token_revoked", "token_invalid")
    run(scenario())


def test_reconnect_with_token_and_token_is_per_kind(make_hub):
    hub, port = make_hub()

    async def scenario():
        async with AsyncExitStack() as stack:
            ext, welcome = await pair_browser(stack, hub, port)
            token = welcome["payload"]["token"]
            ext2 = await open_ws(stack, port, origin=EXT_ORIGIN)
            await hello_browser(ext2, {"method": "token", "token": token})
            w2 = await recv(ext2)
            assert w2["type"] == "welcome" and "token" not in w2["payload"]
            # o token do navegador não abre uma sessão de app
            app = await open_ws(stack, port)
            await hello_token(app, token)
            err = await recv(app)
            assert err["type"] == "error"
    run(scenario())


def test_revoke_all_clears_both_kinds(make_hub):
    hub, port = make_hub()

    async def scenario():
        async with AsyncExitStack() as stack:
            await pair_app(stack, hub, port)
            await pair_browser(stack, hub, port)
            assert hub.revoke("all")
            st = hub.status()
            assert not st["devices"]["desktop"]["paired"] and not st["devices"]["browser"]["paired"]
    run(scenario())
