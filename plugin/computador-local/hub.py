"""Servidor do protocolo Cortex Desktop: aceita o app pareado por WebSocket e roteia as chamadas.

O servidor roda numa thread própria, com loop asyncio próprio, para não depender do loop do Cortex. As
ferramentas (que rodam no loop do Cortex) chamam `DeviceHub.call`, que atravessa para o loop do servidor.

Segurança resumida (detalhes em PROTOCOL.md):
  - só quadros de texto JSON, até 2 MiB; conexão com cabeçalho Origin de página web é recusada (CSWSH). A única
    origem aceita é a de uma EXTENSÃO (`chrome-extension://<id>`), que uma página web não consegue forjar, e só para
    dispositivo `browser`;
  - o `hello` precisa chegar em 10 s; o token nunca vai na URL;
  - uma conexão ativa por TIPO de dispositivo: o app "desktop" e a extensão "browser" convivem;
  - roteamento das ferramentas browser_*: o app desktop tem precedência; a extensão direta atende quando o app não
    está conectado ou o app responde `browser_not_connected` (a extensão dele está desligada). Pausado NUNCA cai
    para a extensão. Ferramentas que não são browser_* só vão ao app: a extensão nunca as recebe;
  - heartbeat em JSON; 2 pings sem resposta derrubam a conexão;
  - app desconectado no meio de uma chamada: a chamada falha na hora, sem esperar o prazo.
"""
from __future__ import annotations

import asyncio
import collections
import threading
import time
from http import HTTPStatus
from typing import Any, Callable, Deque, Dict, Iterable, List, Optional

from websockets.asyncio.server import serve
from websockets.exceptions import ConnectionClosed

from . import protocol as P
from .pairing import PairingError, PairingStore

# `_handshake` captura PairingError, mas o import acima só traz o nome para dentro do módulo: o except
# continuava dependendo disso implicitamente. O alias explícito deixa a dependência à vista e evita que
# uma limpeza de imports transforme toda falha de pareamento em NameError (que viraria fechamento 1011
# sem mensagem `error`).
PairingError = PairingError


class HubError(Exception):
    """Falha de transporte (não é erro da ferramenta). `code` guia a mensagem ao modelo."""

    def __init__(self, code: str, message: str):
        super().__init__(message)
        self.code = code
        self.message = message


class _Conn:
    """Estado de uma conexão autenticada. Só o loop do servidor mexe nele."""

    def __init__(self, ws: Any, device_id: str, paused: bool, kind: str = P.DEFAULT_KIND,
                 capabilities: Optional[tuple] = None):
        self.ws = ws
        self.device_id = device_id
        self.paused = paused
        self.kind = kind
        self.capabilities = tuple(capabilities) if capabilities is not None else tuple(P.tools_for_kind(kind))
        self.pending: Dict[str, "asyncio.Future[dict]"] = {}
        self.sem = asyncio.Semaphore(P.MAX_PENDING_PER_DEVICE)
        self.ping_ids: Deque[str] = collections.deque(maxlen=4)
        self.awaiting_pong = False
        self.missed = 0
        self.folders_count = 0
        self.apps_count = 0
        self.closing = False

    async def send(self, msg: dict) -> None:
        await self.ws.send(P.encode(msg))


class DeviceHub:
    def __init__(self, store: PairingStore, *, heartbeat_s: float = P.HEARTBEAT_INTERVAL_S,
                 hello_timeout_s: float = P.HELLO_TIMEOUT_S, missed_limit: int = 2,
                 trust_proxy: bool = False, log_size: int = 200, grace_s: float = P.SERVER_GRACE_S,
                 clock: Callable[[], float] = time.time, allowed_extension_origins: Optional[Iterable[str]] = None):
        self.store = store
        self.grace_s = grace_s
        self.heartbeat_s = heartbeat_s
        self.hello_timeout_s = hello_timeout_s
        self.missed_limit = missed_limit
        self.trust_proxy = trust_proxy
        self._clock = clock
        self.log: Deque[dict] = collections.deque(maxlen=log_size)
        self.host: Optional[str] = None
        self.port: Optional[int] = None
        self.last_error: str = ""          # falha ao subir o servidor
        self.last_conn_error: str = ""     # última falha inesperada numa conexão (depuração)
        self._loop: Optional[asyncio.AbstractEventLoop] = None
        self._thread: Optional[threading.Thread] = None
        self._stop_evt: Optional[asyncio.Event] = None
        self._started = threading.Event()
        # Lista opcional de origens de extensão aceitas (ex. chrome-extension://<id>). Vazia: qualquer extensão
        # pode TENTAR conectar, mas continua precisando de código de pareamento ou token válido.
        self.allowed_extension_origins = frozenset(o.strip() for o in (allowed_extension_origins or ()) if o.strip())
        self._conns: Dict[str, _Conn] = {}      # tipo de dispositivo -> conexão ativa

    @property
    def _conn(self) -> Optional[_Conn]:
        """Conexão do app desktop (compatibilidade: o servidor nasceu com um único dispositivo)."""
        return self._conns.get("desktop")

    # ============================================================
    # Ciclo de vida
    # ============================================================
    @property
    def running(self) -> bool:
        return bool(self._thread and self._thread.is_alive() and self._started.is_set() and not self.last_error)

    def start(self, host: str = "127.0.0.1", port: int = 0, wait_s: float = 5.0) -> int:
        """Sobe o servidor e devolve a porta real. Levanta RuntimeError se não subir."""
        if self.running:
            return int(self.port or 0)
        self.last_error = ""
        self._started.clear()
        self._thread = threading.Thread(target=self._thread_main, args=(host, port), daemon=True,
                                        name="computador-local-ws")
        self._thread.start()
        if not self._started.wait(wait_s) or self.last_error:
            err = self.last_error or "tempo esgotado ao subir o servidor"
            raise RuntimeError(err)
        return int(self.port or 0)

    def stop(self) -> None:
        loop, th = self._loop, self._thread
        if loop and self._stop_evt and th and th.is_alive():
            loop.call_soon_threadsafe(self._stop_evt.set)
            th.join(timeout=5)
        self._loop = None
        self._thread = None
        self._started.clear()

    def _thread_main(self, host: str, port: int) -> None:
        loop = asyncio.new_event_loop()
        asyncio.set_event_loop(loop)
        self._loop = loop
        try:
            loop.run_until_complete(self._main(host, port))
        except Exception as e:  # noqa: BLE001 - a thread não pode morrer calada
            self.last_error = f"{type(e).__name__}: {e}"
            self._started.set()
        finally:
            try:
                loop.run_until_complete(loop.shutdown_asyncgens())
            finally:
                loop.close()

    async def _main(self, host: str, port: int) -> None:
        self._stop_evt = asyncio.Event()
        server = await serve(
            self._handler, host, port,
            subprotocols=[P.SUBPROTOCOL],      # type: ignore[list-item]
            max_size=P.MAX_FRAME_BYTES,        # quadro maior fecha com 1009
            ping_interval=None, ping_timeout=None,   # o heartbeat é o JSON ping/pong do protocolo
            compression=None,
            process_request=self._process_request,
        )
        self.host = host
        self.port = server.sockets[0].getsockname()[1]
        self._started.set()
        await self._stop_evt.wait()
        server.close()
        await server.wait_closed()

    def _process_request(self, connection: Any, request: Any):
        """Recusa conexão de navegador: o app não manda Origin, uma página web manda (CSWSH).
        Exceção: a origem de uma extensão (`chrome-extension://...`), que página web nenhuma consegue forjar."""
        origin = request.headers.get("Origin")
        if origin is None:
            return None
        if self.is_extension_origin(origin) and (
                not self.allowed_extension_origins or origin in self.allowed_extension_origins):
            return None
        return connection.respond(HTTPStatus.FORBIDDEN, "origem não permitida\n")

    @staticmethod
    def is_extension_origin(origin: Optional[str]) -> bool:
        return isinstance(origin, str) and origin.startswith("chrome-extension://") and len(origin) > 19 \
            and "/" not in origin[19:]

    # ============================================================
    # Conexão
    # ============================================================
    def _origin_of(self, ws: Any) -> str:
        """Origem para o limite de tentativas. Atrás de proxy confiável, o último valor do X-Forwarded-For
        (o que o PRÓPRIO proxy acrescentou); sem proxy confiável o cabeçalho é ignorado, pois é forjável."""
        if self.trust_proxy:
            xff = ws.request.headers.get("X-Forwarded-For") if ws.request else None
            if xff:
                last = xff.split(",")[-1].strip()
                if last:
                    return last[:64]
        peer = ws.remote_address
        return str(peer[0]) if peer else "unknown"

    async def _fatal(self, ws: Any, code: str, message: str, close_code: Optional[int] = None, **extra: Any) -> None:
        payload = {"code": code, "message": message, "fatal": True}
        payload.update({k: v for k, v in extra.items() if v is not None})
        try:
            await ws.send(P.encode(P.make("error", payload)))
        except Exception:  # noqa: BLE001
            pass
        try:
            await ws.close(close_code or P.CLOSE_CODES.get(code, 1011), code)
        except Exception:  # noqa: BLE001
            pass

    async def _handler(self, ws: Any) -> None:
        conn: Optional[_Conn] = None
        try:
            if ws.subprotocol != P.SUBPROTOCOL:
                await ws.close(P.CLOSE_CODES["bad_frame"], "subprotocolo")
                return
            conn = await self._handshake(ws)
            if conn is None:
                return
            await self._serve_conn(conn)
        except ConnectionClosed:
            pass
        except Exception as e:  # noqa: BLE001
            self.last_conn_error = f"{type(e).__name__}: {e}"
            try:
                await ws.close(1011, "internal")
            except Exception:  # noqa: BLE001
                pass
        finally:
            if conn is not None:
                self._drop(conn)

    async def _handshake(self, ws: Any) -> Optional[_Conn]:
        origin = self._origin_of(ws)
        try:
            raw = await asyncio.wait_for(ws.recv(), self.hello_timeout_s)
        except asyncio.TimeoutError:
            await self._fatal(ws, "hello_timeout", "o hello não chegou a tempo")
            return None
        except ConnectionClosed:
            return None
        try:
            msg = P.decode(raw)
            if msg["type"] != "hello":
                raise P.ProtocolError("bad_frame", "a primeira mensagem deve ser hello")
            hello = P.parse_hello(msg["payload"])
        except P.ProtocolError as e:
            await self._fatal(ws, e.code, e.message, **e.extra)
            return None
        try:
            ws_origin = ws.request.headers.get("Origin") if ws.request else None
            if self.is_extension_origin(ws_origin) and hello["kind"] != "browser":
                # Uma extensão só pode ser dispositivo "browser": nunca se passa pelo app (arquivos, terminal).
                raise P.ProtocolError("bad_frame", "origem de extensão só pode ser dispositivo browser")
        except P.ProtocolError as e:
            await self._fatal(ws, e.code, e.message, **e.extra)
            return None
        try:
            if hello["method"] == "pairing_code":
                res = self.store.redeem(hello["code"], origin, hello["device"], hello["kind"])
            else:
                res = self.store.authenticate_token(hello["token"], origin, hello["kind"])
        except PairingError as e:
            await self._fatal(ws, e.code, e.message, retry_after_s=e.retry_after_s)
            return None
        except OSError:
            await self._fatal(ws, "internal", "falha ao gravar o pareamento")
            return None

        device = res["device"]
        # Uma conexão por vez: a nova substitui a antiga. Se o pareamento trocou de dispositivo, a antiga é revogada.
        kind = hello["kind"]
        old = self._conns.get(kind)
        if old is not None:
            if res.get("replaced_device_id") and res["replaced_device_id"] == old.device_id:
                await self._send_revoked(old)
            else:
                await self._kick(old, "replaced", "uma nova conexão deste dispositivo substituiu esta", 4009)
        conn = _Conn(ws, device["device_id"], hello["paused"], kind, hello["capabilities"])
        self._conns[kind] = conn
        payload: Dict[str, Any] = {
            "device_id": device["device_id"], "session_id": P.new_id(),
            "heartbeat_interval_s": max(5, int(self.heartbeat_s)),     # o schema exige de 5 a 120
            "limits": P.welcome_limits(),
        }
        if kind != P.DEFAULT_KIND:
            payload["kind"] = kind                # o app desktop antigo não vê campo novo
        if "token" in res:
            payload["token"] = res["token"]       # única vez que o token sai do servidor
        await conn.send(P.make("welcome", payload))
        return conn

    async def _kick(self, conn: _Conn, code: str, message: str, close_code: int) -> None:
        conn.closing = True
        try:
            await conn.send(P.make("error", {"code": code, "message": message, "fatal": True}))
            await conn.ws.close(close_code, code)
        except Exception:  # noqa: BLE001
            pass

    async def _send_revoked(self, conn: _Conn) -> None:
        conn.closing = True
        try:
            await conn.send(P.make("revoked", {}))
            await conn.ws.close(P.CLOSE_REVOKED, "revoked")
        except Exception:  # noqa: BLE001
            pass

    def _drop(self, conn: _Conn) -> None:
        """Tira a conexão e faz toda chamada pendente falhar na hora (app caiu no meio)."""
        if self._conns.get(conn.kind) is conn:
            del self._conns[conn.kind]
        what = "a extensão do navegador" if conn.kind == "browser" else "o app Cortex Desktop"
        for fut in list(conn.pending.values()):
            if not fut.done():
                fut.set_exception(HubError("disconnected", f"{what} desconectou durante a chamada"))
        conn.pending.clear()

    async def _serve_conn(self, conn: _Conn) -> None:
        hb = asyncio.create_task(self._heartbeat(conn))
        try:
            async for raw in conn.ws:
                if isinstance(raw, bytes):
                    await conn.ws.close(P.CLOSE_FRAME_TOO_BIG, "binario")
                    return
                await self._on_message(conn, raw)
        finally:
            hb.cancel()

    async def _on_message(self, conn: _Conn, raw: str) -> None:
        try:
            msg = P.decode(raw)
        except P.ProtocolError as e:
            if e.fatal:
                await self._kick(conn, e.code, e.message, P.CLOSE_CODES.get(e.code, 4400))
                return
            payload = {"code": e.code, "message": e.message, "fatal": False}
            payload.update({k: v for k, v in e.extra.items() if v is not None})
            await conn.send(P.make("error", payload))
            return
        kind, payload = msg["type"], msg["payload"]
        if kind == "response":
            fut = conn.pending.get(msg["id"])
            if fut is not None and not fut.done():
                fut.set_result(payload)
        elif kind == "pong":
            if msg["id"] in conn.ping_ids:
                conn.awaiting_pong = False
                conn.missed = 0
                self.store.touch(conn.kind)
            if isinstance(payload.get("paused"), bool):
                conn.paused = payload["paused"]
        elif kind == "event":
            self._on_event(conn, payload)
        else:   # hello fora de hora
            await conn.send(P.make("error", {"code": "bad_frame", "message": "mensagem inesperada",
                                             "fatal": False, "reply_to": msg["id"]}))

    def _on_event(self, conn: _Conn, payload: dict) -> None:
        name = payload.get("name")
        if name == "pause_changed" and isinstance(payload.get("paused"), bool):
            conn.paused = payload["paused"]
        elif name == "permissions_changed":
            f, a = payload.get("folders_count"), payload.get("apps_count")
            if isinstance(f, int) and isinstance(a, int) and not isinstance(f, bool) and not isinstance(a, bool):
                conn.folders_count, conn.apps_count = max(0, f), max(0, a)
        elif name == "action_log":
            # Só campos conhecidos e curtos: o log do dashboard nunca guarda o que o app não deveria mandar.
            entry = {"source": "extension" if conn.kind == "browser" else "app", "at": str(payload.get("at") or "")[:40],
                     "tool": str(payload.get("tool") or "")[:20],
                     "requester": P._clean(str(payload.get("requester") or ""), 80),
                     "target": P._clean(str(payload.get("target") or ""), 512),
                     "outcome": "ok" if payload.get("outcome") == "ok" else "error",
                     "error_code": str(payload.get("error_code") or "")[:40]}
            self.log.append(entry)

    async def _heartbeat(self, conn: _Conn) -> None:
        try:
            while True:
                await asyncio.sleep(self.heartbeat_s)
                if conn.awaiting_pong:
                    conn.missed += 1
                    if conn.missed >= self.missed_limit:
                        await conn.ws.close(P.CLOSE_HEARTBEAT, "heartbeat")
                        return
                pid = P.new_id()
                conn.ping_ids.append(pid)
                conn.awaiting_pong = True
                await conn.send(P.make("ping", {}, pid))
        except (ConnectionClosed, asyncio.CancelledError):
            return

    # ============================================================
    # Chamadas (vindas das ferramentas)
    # ============================================================
    async def call(self, wire_tool: str, params: dict, timeout_ms: int = P.DEFAULT_TIMEOUT_MS,
                   requester: str = "Cortex") -> dict:
        """Roda uma ferramenta no app. Devolve o payload do response (ok true ou false) já validado.
        Levanta HubError para falha de transporte (app ausente, desconectado, prazo do servidor)."""
        loop = self._loop
        if not self.running or loop is None:
            raise HubError("not_running", "o servidor do protocolo não está ativo")
        fut = asyncio.run_coroutine_threadsafe(self._call(wire_tool, params, timeout_ms, requester), loop)
        try:
            return await asyncio.wrap_future(fut)
        except asyncio.CancelledError:
            fut.cancel()       # propaga o cancelamento: o loop do servidor manda `cancel` ao app
            raise

    def _usable(self, kind: str, wire_tool: str) -> Optional[_Conn]:
        conn = self._conns.get(kind)
        if conn is None or conn.closing or wire_tool not in conn.capabilities:
            return None
        return conn

    def route_for(self, wire_tool: str) -> str:
        """Quem atende a ferramenta agora: "app", "extension" ou "none" (precedência em PROTOCOL.md, seção 13)."""
        if P.is_browser_tool(wire_tool):
            if self._usable("desktop", wire_tool) is not None:
                return "app"
            return "extension" if self._usable("browser", wire_tool) is not None else "none"
        return "app" if self._usable("desktop", wire_tool) is not None else "none"

    async def _call(self, wire_tool: str, params: dict, timeout_ms: int, requester: str) -> dict:
        if not P.is_browser_tool(wire_tool):
            conn = self._usable("desktop", wire_tool)
            if conn is None:
                browser = self._conns.get("browser")
                if browser is not None and not browser.closing:
                    # A extensão direta só oferece browser_*: erro claro, nada é enviado a ela.
                    raise HubError("unsupported_by_device", "só a extensão do navegador está conectada, e ela não "
                                   "executa esta ferramenta; é preciso o app Cortex Desktop")
                raise HubError("device_offline", "nenhum app Cortex Desktop conectado")
            return await self._call_on(conn, wire_tool, params, timeout_ms, requester)
        app, ext = self._usable("desktop", wire_tool), self._usable("browser", wire_tool)
        if app is None and ext is None:
            raise HubError("device_offline", "nem o app Cortex Desktop nem a extensão do navegador estão conectados")
        if app is None:
            return await self._call_on(ext, wire_tool, params, timeout_ms, requester)
        res = await self._call_on(app, wire_tool, params, timeout_ms, requester)
        # O app responde `browser_not_connected` ANTES de agir (a extensão dele está desligada): repetir na extensão
        # direta não duplica ação. `paused` e qualquer outro erro NÃO caem para a extensão (pausa é decisão do usuário).
        if ext is not None and not res["ok"] and res["error"]["code"] == "browser_not_connected":
            return await self._call_on(ext, wire_tool, params, timeout_ms, requester)
        return res

    async def _call_on(self, conn: _Conn, wire_tool: str, params: dict, timeout_ms: int, requester: str) -> dict:
        if conn.closing:
            raise HubError("device_offline", "dispositivo desconectando")
        if wire_tool not in conn.capabilities or (conn.kind == "browser" and not P.is_browser_tool(wire_tool)):
            raise HubError("unsupported_by_device", "este dispositivo não oferece essa ferramenta")
        timeout_ms = max(P.MIN_TIMEOUT_MS, min(int(timeout_ms), P.max_timeout_for(wire_tool)))
        target = P.target_of(wire_tool, params)
        outcome: Dict[str, Any] = {"source": "server", "at": self._iso(), "tool": wire_tool, "device": conn.kind,
                                   "requester": requester[:80], "target": target,
                                   "outcome": "error", "error_code": "cancelled"}   # vale se a chamada for cancelada
        try:
            if conn.paused:
                # Recusa na origem pelo último estado conhecido: nem sai da rede.
                res = {"ok": False, "tool": wire_tool,
                       "error": {"code": "paused", "message": "o app está pausado pelo usuário"}}
            else:
                res = await self._roundtrip(conn, wire_tool, params, timeout_ms, requester)
            outcome["outcome"] = "ok" if res["ok"] else "error"
            outcome["error_code"] = "" if res["ok"] else res["error"]["code"]
            return res
        except HubError as e:
            outcome.update(outcome="error", error_code=e.code)
            raise
        finally:
            self.log.append(outcome)

    async def _roundtrip(self, conn: _Conn, wire_tool: str, params: dict, timeout_ms: int, requester: str) -> dict:
        loop = asyncio.get_running_loop()
        deadline = loop.time() + timeout_ms / 1000 + self.grace_s
        # No máximo 4 simultâneas por dispositivo: o excesso espera na fila, e a espera conta no prazo.
        try:
            await asyncio.wait_for(conn.sem.acquire(), timeout=max(0.001, deadline - loop.time()))
        except asyncio.TimeoutError:
            raise HubError("timeout", "o dispositivo está ocupado e a fila estourou o prazo")
        rid = P.new_id()
        fut: "asyncio.Future[dict]" = loop.create_future()
        try:
            conn.pending[rid] = fut
            msg = P.make("request", {"tool": wire_tool, "params": params, "timeout_ms": timeout_ms,
                                     "requester": {"label": requester[:80]}}, rid)
            try:
                await conn.send(msg)
            except P.ProtocolError as e:
                raise HubError("too_large", e.message)
            except ConnectionClosed:
                raise HubError("disconnected", "o dispositivo desconectou")
            try:
                payload = await asyncio.wait_for(fut, timeout=max(0.001, deadline - loop.time()))
            except asyncio.TimeoutError:
                await self._send_cancel(conn, rid)
                raise HubError("timeout", "o dispositivo não respondeu no prazo")
            except asyncio.CancelledError:
                await self._send_cancel(conn, rid)
                raise
        finally:
            conn.pending.pop(rid, None)
            conn.sem.release()
        try:
            return P.check_response(wire_tool, payload)
        except ValueError:
            raise HubError("bad_response", "o dispositivo mandou uma resposta fora do protocolo")

    async def _send_cancel(self, conn: _Conn, target_id: str) -> None:
        try:
            await conn.send(P.make("cancel", {"target_id": target_id}))
        except Exception:  # noqa: BLE001 - cancelar é melhor esforço
            pass

    # ============================================================
    # Consulta e controle (vindos das rotas HTTP)
    # ============================================================
    def revoke(self, kind: str = P.DEFAULT_KIND) -> Optional[str]:
        """Revoga o dispositivo pareado do tipo dado (padrão: o app) e derruba a conexão ativa dele.
        `kind="all"` revoga os dois (retorna o id do app, ou o da extensão se não havia app)."""
        if kind == "all":
            ids = [self.revoke(k) for k in P.DEVICE_KINDS]
            return next((i for i in ids if i), None)
        dev_id = self.store.revoke(kind)
        conn, loop = self._conns.get(kind), self._loop
        if conn is not None and loop is not None and dev_id and conn.device_id == dev_id:
            asyncio.run_coroutine_threadsafe(self._send_revoked(conn), loop)
        return dev_id

    def _kind_status(self, kind: str) -> dict:
        conn = self._conns.get(kind)
        return {"paired": self.store.is_paired(kind), "device": self.store.device(kind),
                "connected": conn is not None and not conn.closing,
                "paused": bool(conn.paused) if conn else None}

    def status(self) -> dict:
        """Os campos de nível superior descrevem o app desktop (como sempre); `devices` traz os dois tipos."""
        conn = self._conn
        dev = self.store.device()
        devices = {k: self._kind_status(k) for k in P.DEVICE_KINDS}
        return {
            "listening": self.running, "host": self.host, "port": self.port,
            "paired": dev is not None, "connected": conn is not None and not conn.closing,
            "paused": bool(conn.paused) if conn else None,
            "folders_count": conn.folders_count if conn else None,
            "apps_count": conn.apps_count if conn else None,
            "device": dev, "pending_code": self.store.has_pending_code(),
            "devices": devices,
            "paired_any": any(d["paired"] for d in devices.values()),
            "connected_any": any(d["connected"] for d in devices.values()),
            # Quem atende as ferramentas do navegador agora (precedência: app, depois extensão).
            "browser_route": self.route_for("browser_tabs"),
        }

    def recent_log(self, limit: int = 100) -> list:
        return list(self.log)[-limit:]

    def _iso(self) -> str:
        return time.strftime("%Y-%m-%dT%H:%M:%SZ", time.gmtime(self._clock()))
