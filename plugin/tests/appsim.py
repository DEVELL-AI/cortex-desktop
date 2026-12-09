"""Simulador do app Cortex Desktop para os testes: um cliente WebSocket que fala o protocolo v1."""
import asyncio
import json
import secrets

from websockets.asyncio.client import connect
from websockets.exceptions import ConnectionClosed

SUBPROTOCOL = "cortex-desktop.v1"
DEVICE = {"name": "Mac do Fernando", "os": "macos", "app_version": "0.1.0", "locale": "pt-BR"}


def frame(type_, payload=None, id_=None):
    return {"v": 1, "id": id_ or secrets.token_urlsafe(12), "type": type_, "payload": payload or {}}


async def open_ws(stack, port, headers=None, origin=None, subprotocols=(SUBPROTOCOL,)):
    """Abre a conexão e a registra na pilha, que fecha tudo ao final do cenário."""
    cm = connect(f"ws://127.0.0.1:{port}", subprotocols=list(subprotocols) or None, origin=origin,
                 additional_headers=headers, compression=None, ping_interval=None, max_size=None, open_timeout=5)
    return await stack.enter_async_context(cm)


async def send(ws, type_, payload=None, id_=None):
    await ws.send(json.dumps(frame(type_, payload, id_)))


async def recv(ws, timeout=5):
    return json.loads(await asyncio.wait_for(ws.recv(), timeout))


async def hello_code(ws, code, paused=False, device=None):
    await send(ws, "hello", {"auth": {"method": "pairing_code", "code": code},
                             "device": device or DEVICE, "paused": paused})


async def hello_token(ws, token, paused=False):
    await send(ws, "hello", {"auth": {"method": "token", "token": token}, "device": DEVICE, "paused": paused})


async def pair(stack, hub, port, paused=False, headers=None):
    """Gera um código no servidor, pareia e devolve (ws, mensagem welcome)."""
    code = hub.store.issue_code()["code"]
    ws = await open_ws(stack, port, headers=headers)
    await hello_code(ws, code, paused=paused)
    welcome = await recv(ws)
    assert welcome["type"] == "welcome", welcome
    return ws, welcome


async def recv_request(ws, timeout=5):
    while True:
        msg = await recv(ws, timeout)
        if msg["type"] == "request":
            return msg


async def drain(ws, timeout=5):
    """Lê até a conexão fechar. Devolve (mensagens recebidas, código de fechamento)."""
    msgs = []
    try:
        while True:
            msgs.append(json.loads(await asyncio.wait_for(ws.recv(), timeout)))
    except ConnectionClosed as e:
        return msgs, (e.rcvd.code if e.rcvd else None)
    except (asyncio.TimeoutError, TimeoutError):
        # Sem fechamento dentro do timeout: devolve o que chegou e None como código.
        return msgs, None


def spawn_drain(ws):
    """Começa a ler em segundo plano. A biblioteca cliente só entrega um quadro já recebido se houver um
    recv pendente no momento do fechamento; por isso quem vai derrubar a conexão precisa disto antes."""
    return asyncio.create_task(drain(ws))


async def wait_for(predicate, timeout=3.0):
    """Espera uma condição do servidor (que roda em outra thread) ficar verdadeira."""
    loop = asyncio.get_running_loop()
    end = loop.time() + timeout
    while loop.time() < end:
        if predicate():
            return True
        await asyncio.sleep(0.02)
    return predicate()


def ok_response(tool, result):
    return {"ok": True, "tool": tool, "result": result}


def err_response(code, message=""):
    return {"ok": False, "error": {"code": code, "message": message}}
