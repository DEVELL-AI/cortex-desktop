"""Testes de integração do servidor do protocolo: WebSocket real em 127.0.0.1, app simulado como cliente."""
import asyncio
import json
import time
from contextlib import AsyncExitStack

import pytest
from websockets.exceptions import InvalidStatus

from appsim import (DEVICE, drain, err_response, hello_code, hello_token, ok_response, open_ws, pair, recv,
                    recv_request, send, spawn_drain, wait_for)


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


FILE_READ = {"path": "/Users/ana/a.txt", "encoding": "utf8", "max_bytes": 1000}


# ---------- pareamento e reconexão ----------
def test_pairing_gives_welcome_with_token_and_limits(make_hub, P):
    hub, port = make_hub()

    async def scenario():
        async with AsyncExitStack() as stack:
            ws, welcome = await pair(stack, hub, port)
            p = welcome["payload"]
            assert P.TOKEN_RE.match(p["token"]) and p["heartbeat_interval_s"] >= 5
            assert p["limits"]["max_frame_bytes"] == 2 * 1024 * 1024
            assert hub.status()["connected"] and hub.status()["paired"]
    run(scenario())


def test_reconnect_with_token_replaces_old_connection(make_hub):
    hub, port = make_hub()

    async def scenario():
        async with AsyncExitStack() as stack:
            ws1, w1 = await pair(stack, hub, port)
            reader = spawn_drain(ws1)          # lendo antes de a nova conexão derrubar a antiga
            ws2 = await open_ws(stack, port)
            await hello_token(ws2, w1["payload"]["token"])
            w2 = await recv(ws2)
            assert w2["type"] == "welcome" and "token" not in w2["payload"]      # o token só sai no pareamento
            assert w2["payload"]["device_id"] == w1["payload"]["device_id"]
            msgs, code = await reader
            assert msgs[0]["type"] == "error" and msgs[0]["payload"]["code"] == "replaced" and code == 4009
    run(scenario())


def test_new_pairing_revokes_the_previous_connection(make_hub):
    hub, port = make_hub()

    async def scenario():
        async with AsyncExitStack() as stack:
            ws1, _ = await pair(stack, hub, port)
            reader = spawn_drain(ws1)          # lendo antes de o novo pareamento revogar a antiga
            ws2, w2 = await pair(stack, hub, port)
            msgs, code = await reader
            assert [m["type"] for m in msgs] == ["revoked"] and code == 4001
            assert w2["type"] == "welcome"
    run(scenario())


def test_invalid_token_and_invalid_code_are_fatal(make_hub):
    hub, port = make_hub()

    async def scenario():
        async with AsyncExitStack() as stack:
            ws = await open_ws(stack, port)
            await hello_token(ws, "A" * 43)
            msgs, code = await drain(ws)
            assert msgs[0]["payload"]["code"] == "token_invalid" and msgs[0]["payload"]["fatal"] and code == 4401
            ws = await open_ws(stack, port)
            await hello_code(ws, "ZZZZ-ZZZZ")
            msgs, code = await drain(ws)
            assert msgs[0]["payload"]["code"] == "pairing_invalid" and code == 4401
    run(scenario())


def test_origin_rate_limit_over_the_wire(make_hub):
    hub, port = make_hub()

    async def scenario():
        async with AsyncExitStack() as stack:
            for _ in range(5):
                ws = await open_ws(stack, port)
                await hello_code(ws, "ZZZZ-ZZZZ")
                msgs, _code = await drain(ws)
                assert msgs[0]["payload"]["code"] == "pairing_invalid"
            ws = await open_ws(stack, port)
            await hello_code(ws, hub.store.issue_code()["code"])      # nem o código certo passa durante o bloqueio
            msgs, code = await drain(ws)
            assert msgs[0]["payload"]["code"] == "rate_limited" and msgs[0]["payload"]["retry_after_s"] > 0
            assert code == 4429
    run(scenario())


def test_forwarded_header_is_ignored_without_trusted_proxy(make_hub):
    hub, port = make_hub(trust_proxy=False)

    async def scenario():
        async with AsyncExitStack() as stack:
            for i in range(5):                                       # o atacante varia o cabeçalho forjado
                ws = await open_ws(stack, port, headers={"X-Forwarded-For": f"10.0.0.{i}"})
                await hello_code(ws, "ZZZZ-ZZZZ")
                await drain(ws)
            ws = await open_ws(stack, port, headers={"X-Forwarded-For": "10.0.0.99"})
            await hello_code(ws, hub.store.issue_code()["code"])
            msgs, _ = await drain(ws)
            assert msgs[0]["payload"]["code"] == "rate_limited"
    run(scenario())


def test_forwarded_header_last_value_is_used_with_trusted_proxy(make_hub):
    hub, port = make_hub(trust_proxy=True)

    async def scenario():
        async with AsyncExitStack() as stack:
            for _ in range(5):
                ws = await open_ws(stack, port, headers={"X-Forwarded-For": "6.6.6.6"})
                await hello_code(ws, "ZZZZ-ZZZZ")
                await drain(ws)
            # outro cliente, atrás do mesmo proxy, não é afetado
            ws, welcome = await pair(stack, hub, port, headers={"X-Forwarded-For": "8.8.8.8"})
            assert welcome["type"] == "welcome"
            # o valor que vale é o ÚLTIMO (acrescentado pelo proxy); um prefixo forjado não ajuda
            ws2 = await open_ws(stack, port, headers={"X-Forwarded-For": "1.2.3.4, 6.6.6.6"})
            await hello_code(ws2, hub.store.issue_code()["code"])
            msgs, _ = await drain(ws2)
            assert msgs[0]["payload"]["code"] == "rate_limited"
    run(scenario())


# ---------- quadros inválidos e conexão ----------
def test_hello_timeout(make_hub):
    hub, port = make_hub(hello_timeout_s=0.3)

    async def scenario():
        async with AsyncExitStack() as stack:
            ws = await open_ws(stack, port)
            msgs, code = await drain(ws)
            assert msgs[0]["payload"]["code"] == "hello_timeout" and code == 4408
    run(scenario())


def test_first_message_must_be_hello(make_hub):
    hub, port = make_hub()

    async def scenario():
        async with AsyncExitStack() as stack:
            ws = await open_ws(stack, port)
            await send(ws, "pong")
            msgs, code = await drain(ws)
            assert msgs[0]["payload"]["code"] == "bad_frame" and code == 4400
    run(scenario())


def test_binary_frame_before_hello_is_refused(make_hub):
    hub, port = make_hub()

    async def scenario():
        async with AsyncExitStack() as stack:
            ws = await open_ws(stack, port)
            await ws.send(b"\x00\x01")
            msgs, code = await drain(ws)
            assert code == 4400
    run(scenario())


def test_browser_origin_is_refused_with_403(make_hub):
    hub, port = make_hub()

    async def scenario():
        async with AsyncExitStack() as stack:
            with pytest.raises(InvalidStatus) as e:
                await open_ws(stack, port, origin="https://site-malicioso.example")
            assert e.value.response.status_code == 403
    run(scenario())


def test_missing_subprotocol_is_rejected(make_hub):
    """Sem `cortex-desktop.v1` no cabeçalho, a conexão é recusada já no aperto de mão (HTTP 400),
    antes de qualquer mensagem do protocolo."""
    hub, port = make_hub()

    async def scenario():
        with pytest.raises(InvalidStatus) as erro:
            async with AsyncExitStack() as stack:
                await open_ws(stack, port, subprotocols=())
        assert erro.value.response.status_code == 400
    run(scenario())


def test_oversized_frame_closes_with_1009(make_hub):
    hub, port = make_hub()

    async def scenario():
        async with AsyncExitStack() as stack:
            ws, _ = await pair(stack, hub, port)
            await ws.send("x" * (2 * 1024 * 1024 + 10))
            _msgs, code = await drain(ws)
            assert code == 1009
    run(scenario())


def test_binary_frame_after_hello_closes_connection(make_hub):
    hub, port = make_hub()

    async def scenario():
        async with AsyncExitStack() as stack:
            ws, _ = await pair(stack, hub, port)
            await ws.send(b"\x00")
            _msgs, code = await drain(ws)
            assert code in (1003, 1009, 4400)
    run(scenario())


def test_invalid_json_after_hello_is_fatal_but_unknown_type_is_not(make_hub):
    hub, port = make_hub()

    async def scenario():
        async with AsyncExitStack() as stack:
            ws, _ = await pair(stack, hub, port)
            await send(ws, "inventado")
            err = await recv(ws)
            assert err["payload"]["code"] == "bad_frame" and err["payload"]["fatal"] is False
            await send(ws, "hello", {"auth": {"method": "token", "token": "A" * 43}, "device": DEVICE})
            err = await recv(ws)
            assert err["payload"]["fatal"] is False                   # hello fora de hora não derruba
            assert hub.status()["connected"]
            await ws.send("isto não é json")
            msgs, code = await drain(ws)
            assert msgs[0]["payload"]["code"] == "bad_frame" and msgs[0]["payload"]["fatal"] and code == 4400
    run(scenario())


# ---------- chamadas ----------
def test_roundtrip_and_log_without_file_content(make_hub):
    hub, port = make_hub()

    async def scenario():
        async with AsyncExitStack() as stack:
            ws, _ = await pair(stack, hub, port)
            call = asyncio.create_task(hub.call("file_read", FILE_READ, requester="Cortex (dashboard)"))
            req = await recv_request(ws)
            p = req["payload"]
            assert p["tool"] == "file_read" and p["params"] == FILE_READ and p["timeout_ms"] == 30000
            assert p["requester"]["label"] == "Cortex (dashboard)"
            await send(ws, "response", ok_response("file_read", {"path": FILE_READ["path"], "encoding": "utf8",
                                                                  "content": "SEGREDO", "size": 7, "truncated": False}),
                       id_=req["id"])
            res = await call
            assert res["ok"] and res["result"]["content"] == "SEGREDO"
            entry = hub.recent_log()[-1]
            assert entry["source"] == "server" and entry["tool"] == "file_read" and entry["outcome"] == "ok"
            assert "SEGREDO" not in json.dumps(entry)
    run(scenario())


def test_tool_error_from_app_is_returned_not_raised(make_hub):
    hub, port = make_hub()

    async def scenario():
        async with AsyncExitStack() as stack:
            ws, _ = await pair(stack, hub, port)
            call = asyncio.create_task(hub.call("file_read", FILE_READ))
            req = await recv_request(ws)
            await send(ws, "response", err_response("permission_denied", "pasta não liberada"), id_=req["id"])
            res = await call
            assert res["ok"] is False and res["error"]["code"] == "permission_denied"
            assert hub.recent_log()[-1]["error_code"] == "permission_denied"
    run(scenario())


def test_malformed_response_becomes_bad_response(make_hub, hub_mod):
    hub, port = make_hub()

    async def scenario():
        async with AsyncExitStack() as stack:
            ws, _ = await pair(stack, hub, port)
            call = asyncio.create_task(hub.call("file_read", FILE_READ))
            req = await recv_request(ws)
            await send(ws, "response", ok_response("app_list", {}), id_=req["id"])     # ferramenta trocada
            with pytest.raises(hub_mod.HubError) as e:
                await call
            assert e.value.code == "bad_response"
    run(scenario())


def test_timeout_sends_cancel_to_the_app(make_hub, hub_mod):
    hub, port = make_hub(grace_s=0.1)

    async def scenario():
        async with AsyncExitStack() as stack:
            ws, _ = await pair(stack, hub, port)
            call = asyncio.create_task(hub.call("file_read", FILE_READ, timeout_ms=1000))
            req = await recv_request(ws)
            with pytest.raises(hub_mod.HubError) as e:
                await call
            assert e.value.code == "timeout"
            cancel = await recv(ws)
            assert cancel["type"] == "cancel" and cancel["payload"]["target_id"] == req["id"]
            assert hub.recent_log()[-1]["error_code"] == "timeout"
    run(scenario())


def test_caller_cancellation_sends_cancel_to_the_app(make_hub):
    hub, port = make_hub()

    async def scenario():
        async with AsyncExitStack() as stack:
            ws, _ = await pair(stack, hub, port)
            call = asyncio.create_task(hub.call("file_read", FILE_READ))
            req = await recv_request(ws)
            call.cancel()
            cancel = await recv(ws)
            assert cancel["type"] == "cancel" and cancel["payload"]["target_id"] == req["id"]
            assert await wait_for(lambda: hub.recent_log() and hub.recent_log()[-1]["error_code"] == "cancelled")
    run(scenario())


def test_disconnect_mid_call_fails_immediately(make_hub, hub_mod):
    hub, port = make_hub()

    async def scenario():
        async with AsyncExitStack() as stack:
            ws, _ = await pair(stack, hub, port)
            call = asyncio.create_task(hub.call("file_read", FILE_READ))     # prazo de 30 s: não pode esperar tudo isso
            await recv_request(ws)
            t0 = time.monotonic()
            await ws.close()
            with pytest.raises(hub_mod.HubError) as e:
                await call
            assert e.value.code == "disconnected" and time.monotonic() - t0 < 5
    run(scenario())


def test_device_offline_when_no_app_and_after_disconnect(make_hub, hub_mod):
    hub, port = make_hub()

    async def scenario():
        with pytest.raises(hub_mod.HubError) as e:
            await hub.call("app_list", {"scope": "all"})
        assert e.value.code == "device_offline"
        async with AsyncExitStack() as stack:
            ws, _ = await pair(stack, hub, port)
            await ws.close()
        assert await wait_for(lambda: not hub.status()["connected"])
        with pytest.raises(hub_mod.HubError) as e:
            await hub.call("app_list", {"scope": "all"})
        assert e.value.code == "device_offline"
        assert hub.status()["paired"]                                # desconectar não desfaz o pareamento
    run(scenario())


def test_paused_app_is_refused_at_the_source_and_resumes(make_hub):
    hub, port = make_hub()

    async def scenario():
        async with AsyncExitStack() as stack:
            ws, _ = await pair(stack, hub, port, paused=True)
            res = await hub.call("file_read", FILE_READ)
            assert res["ok"] is False and res["error"]["code"] == "paused"
            with pytest.raises(asyncio.TimeoutError):                 # nada saiu para a rede
                await recv_request(ws, timeout=0.4)
            await send(ws, "event", {"name": "pause_changed", "paused": False})
            assert await wait_for(lambda: hub.status()["paused"] is False)
            call = asyncio.create_task(hub.call("file_read", FILE_READ))
            req = await recv_request(ws)
            await send(ws, "response", ok_response("file_read", {"path": "/x", "encoding": "utf8", "content": "",
                                                                  "size": 0, "truncated": False}), id_=req["id"])
            assert (await call)["ok"]
    run(scenario())


def test_at_most_four_calls_in_flight(make_hub):
    hub, port = make_hub()

    async def scenario():
        async with AsyncExitStack() as stack:
            ws, _ = await pair(stack, hub, port)
            calls = [asyncio.create_task(hub.call("file_list", {"path": f"/d{i}", "max_entries": 10}))
                     for i in range(5)]
            reqs = [await recv_request(ws) for _ in range(4)]
            with pytest.raises(asyncio.TimeoutError):                 # a quinta espera na fila
                await recv_request(ws, timeout=0.5)

            async def answer(req):
                await send(ws, "response", ok_response("file_list", {"path": req["payload"]["params"]["path"],
                                                                      "entries": [], "truncated": False}), id_=req["id"])
            await answer(reqs[0])
            fifth = await recv_request(ws)
            for r in reqs[1:] + [fifth]:
                await answer(r)
            results = await asyncio.gather(*calls)
            assert all(r["ok"] for r in results)
    run(scenario())


# ---------- heartbeat ----------
def test_heartbeat_keeps_connection_while_app_answers_pings(make_hub):
    hub, port = make_hub(heartbeat_s=0.2)

    async def scenario():
        async with AsyncExitStack() as stack:
            ws, _ = await pair(stack, hub, port)
            loop = asyncio.get_running_loop()
            end, pings = loop.time() + 1.3, 0
            while loop.time() < end:
                try:
                    msg = await recv(ws, timeout=0.3)
                except asyncio.TimeoutError:
                    continue
                if msg["type"] == "ping":
                    pings += 1
                    await send(ws, "pong", {}, id_=msg["id"])
            assert pings >= 3 and hub.status()["connected"]
    run(scenario())


def test_heartbeat_loss_closes_connection(make_hub):
    hub, port = make_hub(heartbeat_s=0.2)

    async def scenario():
        async with AsyncExitStack() as stack:
            ws, _ = await pair(stack, hub, port)
            msgs, code = await drain(ws)                               # o app finge estar travado
            assert any(m["type"] == "ping" for m in msgs) and code == 1001
            assert await wait_for(lambda: not hub.status()["connected"])
    run(scenario())


# ---------- eventos e controle ----------
def test_action_log_event_is_sanitized(make_hub):
    hub, port = make_hub()

    async def scenario():
        async with AsyncExitStack() as stack:
            ws, _ = await pair(stack, hub, port)
            await send(ws, "event", {"name": "action_log", "at": "2026-12-09T10:00:00Z", "tool": "file_read",
                                     "requester": "Cortex\x1b[0m", "target": "/Users/a/b.txt\n", "outcome": "ok",
                                     "content": "SEGREDO", "extra": 1})
            assert await wait_for(lambda: any(e["source"] == "app" for e in hub.recent_log()))
            entry = [e for e in hub.recent_log() if e["source"] == "app"][0]
            assert set(entry) == {"source", "at", "tool", "requester", "target", "outcome", "error_code"}
            assert "SEGREDO" not in json.dumps(entry)
            assert "\x1b" not in entry["requester"] and "\n" not in entry["target"]
    run(scenario())


def test_permissions_changed_event_updates_status(make_hub):
    hub, port = make_hub()

    async def scenario():
        async with AsyncExitStack() as stack:
            ws, _ = await pair(stack, hub, port)
            await send(ws, "event", {"name": "permissions_changed", "folders_count": 3, "apps_count": 5})
            assert await wait_for(lambda: hub.status()["folders_count"] == 3)
            assert hub.status()["apps_count"] == 5
            await send(ws, "event", {"name": "permissions_changed", "folders_count": True, "apps_count": -4})
            await asyncio.sleep(0.2)
            assert hub.status()["folders_count"] == 3                  # bool não vale como inteiro
    run(scenario())


def test_revoke_closes_connection_with_4001(make_hub):
    hub, port = make_hub()

    async def scenario():
        async with AsyncExitStack() as stack:
            ws, welcome = await pair(stack, hub, port)
            assert hub.revoke() == welcome["payload"]["device_id"]
            msgs, code = await drain(ws)
            assert [m["type"] for m in msgs] == ["revoked"] and code == 4001
            assert not hub.status()["paired"]
            assert hub.revoke() is None
    run(scenario())


# ---------- ciclo de vida ----------
def test_stop_makes_calls_fail_with_not_running(make_hub, hub_mod):
    hub, port = make_hub()
    hub.stop()
    assert not hub.running

    async def scenario():
        with pytest.raises(hub_mod.HubError) as e:
            await hub.call("app_list", {"scope": "all"})
        assert e.value.code == "not_running"
    run(scenario())


def test_start_on_busy_port_raises_runtime_error(make_hub, hub_mod, pairing_mod, tmp_path):
    _hub, port = make_hub()
    other = hub_mod.DeviceHub(pairing_mod.PairingStore(tmp_path / "other.json"))
    with pytest.raises(RuntimeError):
        other.start("127.0.0.1", port)
    assert not other.running
