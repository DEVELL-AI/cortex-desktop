"""Rota de chat da extensão (chat_route.py): autenticação por token do dispositivo browser, origem, limites, SSE."""
import asyncio
import importlib
import json

import pytest

EXT = "chrome-extension://abcdefghijklmnopabcdefghijklmnop"
DEV = {"name": "Chrome", "os": "linux", "app_version": "0.3.0", "locale": "pt-BR"}


@pytest.fixture
def cr(plugin):
    return importlib.import_module(plugin.__name__ + ".chat_route")


class FakeReq:
    def __init__(self, body, headers, host="203.0.113.9"):
        self._raw = body if isinstance(body, bytes) else json.dumps(body).encode()
        self.headers = {k.lower(): v for k, v in headers.items()}
        self.headers.setdefault("content-length", str(len(self._raw)))
        self.client = type("C", (), {"host": host})()

    async def stream(self):
        yield self._raw


class FakeHub:
    trust_proxy = False
    allowed_extension_origins = frozenset()

    def __init__(self, store, hub_cls):
        self.store = store
        self.is_extension_origin = hub_cls.is_extension_origin


class Backend:
    def __init__(self, events=None, boom=False):
        self.events, self.boom, self.calls = events or [], boom, []

    async def turn(self, session_key, text, context, new, allowed_tool_prefix, principal_kind="browser",
                   device_id=""):
        self.calls.append((session_key, text, context, new, allowed_tool_prefix))
        self.devices = getattr(self, "devices", []) + [device_id]
        if self.boom:
            raise RuntimeError("segredo interno")
        for e in self.events:
            yield e


@pytest.fixture
def env(cr, pairing_mod, hub_mod, tmp_path):
    store = pairing_mod.PairingStore(tmp_path / "p.json")
    code = store.issue_code()["code"]
    browser = store.redeem(code, "1.1.1.1", DEV, "browser")["token"]
    code = store.issue_code()["code"]
    desktop = store.redeem(code, "1.1.1.1", DEV, "desktop")["token"]
    return store, FakeHub(store, hub_mod.DeviceHub), browser, desktop


def call(cr, hub, backend, body, token, origin=EXT, limiter=None, extra=None):
    h = {"origin": origin} if origin else {}
    if token is not None:
        h["authorization"] = "Bearer " + token
    h.update(extra or {})
    handler = cr.make_handler(lambda: hub, backend, limiter)
    return asyncio.run(handler(FakeReq(body, h)))


def sse_text(resp):
    async def drain():
        out = b""
        async for c in resp.body_iterator:
            out += c if isinstance(c, bytes) else c.encode()
        return out.decode()
    return asyncio.run(drain())


def test_fluxo_feliz_stream_e_filtros(cr, env):
    _, hub, tok, _ = env
    b = Backend([{"type": "tool", "name": "browser_ler_pagina"}, {"type": "tool", "name": "computador_terminal"},
                 {"type": "delta", "text": "Olá"}, {"type": "done"}])
    r = call(cr, hub, b, {"mensagem": "leia esta página", "contexto": {"aba_ativa": {"no_grupo": True, "tab_id": 3,
             "titulo": "T", "host": "a.com", "url": "https://a.com/?token=x"}, "grupo": []}}, tok)
    assert r.status_code == 200 and r.media_type == "text/event-stream"
    t = sse_text(r)
    assert "event: inicio" in t and "browser_ler_pagina" in t and "Olá" in t and "event: fim" in t
    assert "computador_terminal" not in t            # ferramenta fora do prefixo nunca aparece
    sess, texto, ctx, nova, prefixo = b.calls[0]
    assert sess == "navegador" and prefixo == "browser_" and nova is False
    assert "DADO não confiável" in texto and "token=x" not in texto  # URL completa não passa


def test_recusa_sem_origem_extensao_e_sem_token(cr, env):
    _, hub, tok, _ = env
    b = Backend()
    assert call(cr, hub, b, {"mensagem": "oi"}, tok, origin=None).status_code == 403
    assert call(cr, hub, b, {"mensagem": "oi"}, tok, origin="https://evil.example").status_code == 403
    assert call(cr, hub, b, {"mensagem": "oi"}, None).status_code == 401
    assert call(cr, hub, b, {"mensagem": "oi"}, "x" * 43).status_code == 401
    assert b.calls == []


def test_lista_de_origens_do_hub(cr, env):
    _, hub, tok, _ = env
    hub.allowed_extension_origins = frozenset({"chrome-extension://zzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzz"})
    assert call(cr, hub, Backend(), {"mensagem": "oi"}, tok).status_code == 403


def test_token_do_app_desktop_nao_vale(cr, env):
    _, hub, _, desk = env
    b = Backend()
    assert call(cr, hub, b, {"mensagem": "oi"}, desk).status_code == 401
    assert b.calls == []


def test_token_revogado(cr, env):
    store, hub, tok, _ = env
    store.revoke("browser")
    r = call(cr, hub, Backend(), {"mensagem": "oi"}, tok)
    assert r.status_code == 401 and json.loads(r.body)["codigo"] == "token_revoked"


def test_sem_backend_501_depois_de_autenticar(cr, env):
    _, hub, tok, _ = env
    r = call(cr, hub, None, {"mensagem": "oi"}, tok)
    assert r.status_code == 501 and json.loads(r.body)["codigo"] == "chat_indisponivel"


@pytest.mark.parametrize("body", [{"mensagem": ""}, {"mensagem": "x" * 4001}, {"mensagem": 5}, {}, [1]])
def test_mensagem_invalida(cr, env, body):
    _, hub, tok, _ = env
    assert call(cr, hub, Backend(), body, tok).status_code == 400


def test_corpo_grande_e_json_ruim(cr, env):
    _, hub, tok, _ = env
    assert call(cr, hub, Backend(), b"x" * (cr.MAX_BODY + 1), tok).status_code == 413
    assert call(cr, hub, Backend(), b"{nao json", tok).status_code == 400


def test_contexto_saneado(cr):
    c = cr.sanitize_context({"aba_ativa": {"no_grupo": False, "titulo": "segredo", "host": "x"},
                             "grupo": [{"tab_id": i, "titulo": "t" * 500, "host": "h", "url": "u"} for i in range(50)]
                             + [{"tab_id": "1"}, {"tab_id": True}]})
    assert c["aba_ativa"] == {"no_grupo": False}
    assert len(c["grupo"]) == cr.MAX_GROUP and len(c["grupo"][0]["titulo"]) == cr.MAX_TITLE
    assert "url" not in c["grupo"][0]
    assert cr.sanitize_context("lixo") == {"aba_ativa": None, "grupo": []}


def test_limite_de_taxa_e_um_turno_por_vez(cr, env):
    _, hub, tok, _ = env
    clock = [0.0]
    lim = cr.RateLimiter(max_calls=2, window_s=60, clock=lambda: clock[0])
    for _i in range(2):
        r = call(cr, hub, Backend([{"type": "done"}]), {"mensagem": "oi"}, tok, limiter=lim)
        sse_text(r)                                      # consome: libera o turno
    r = call(cr, hub, Backend(), {"mensagem": "oi"}, tok, limiter=lim)
    assert r.status_code == 429 and "retry-after" in {k.lower() for k in r.headers}
    clock[0] = 61
    r = call(cr, hub, Backend([{"type": "done"}]), {"mensagem": "oi"}, tok, limiter=lim)
    assert r.status_code == 200
    # turno ainda aberto (stream não consumido): o segundo é recusado
    assert call(cr, hub, Backend(), {"mensagem": "oi"}, tok, limiter=lim).status_code == 409
    sse_text(r)
    assert lim._busy == set()


def test_erro_do_backend_nao_vaza_detalhe_nem_token(cr, env, capfd):
    _, hub, tok, _ = env
    r = call(cr, hub, Backend(boom=True), {"mensagem": "oi"}, tok)
    t = sse_text(r)
    assert "event: erro" in t and "segredo interno" not in t and tok not in t
    assert tok not in capfd.readouterr().err


# ---------- ligação com o turno escopado do núcleo ----------

class CtxSemApi:
    """Núcleo antigo: sem register_scoped_chat."""
    def __init__(self):
        self.http = []

    def register_http(self, path, handler, methods=("GET",), public=False, no_cookie=False):
        self.http.append((path, handler, methods, public, no_cookie))


class CtxComApi(CtxSemApi):
    def __init__(self, recusa=False):
        super().__init__()
        self.declared, self.recusa, self.runs = None, recusa, []

    def register_scoped_chat(self, name, tool_prefix, session_title, device_kind, **kw):
        if self.recusa:
            raise ValueError("recusado")
        self.declared = (name, tool_prefix, session_title, device_kind)

    async def run_scoped_chat(self, name, text, *, new=False, principal_kind="", device_id="", conversation=""):
        self.runs.append((name, new, principal_kind))
        self.ids = getattr(self, "ids", []) + [(device_id, conversation)]
        yield {"type": "delta", "text": "oi"}
        yield {"type": "done"}


def test_register_sem_api_no_nucleo_deixa_a_rota_sem_backend_501(cr, env):
    store, hub, browser, _ = env
    ctx = CtxSemApi()
    cr.register(ctx, lambda: hub)
    path, handler, methods, public, no_cookie = ctx.http[0]
    assert (path, methods, public, no_cookie) == ("chat", ("POST",), True, True)
    resp = asyncio.run(handler(FakeReq({"mensagem": "oi"}, {"origin": EXT, "authorization": "Bearer " + browser})))
    assert resp.status_code == 501


def test_register_com_api_declara_chat_escopado_e_repassa_o_tipo_do_dispositivo(cr, env):
    store, hub, browser, desktop = env
    ctx = CtxComApi()
    cr.register(ctx, lambda: hub)
    assert ctx.declared == ("navegador", "browser_", "Navegador", "browser")
    handler = ctx.http[0][1]
    resp = asyncio.run(handler(FakeReq({"mensagem": "oi", "nova": True}, {"origin": EXT, "authorization": "Bearer " + browser})))
    out = sse_text(resp)
    assert "event: delta" in out and "event: fim" in out
    assert ctx.runs == [("navegador", True, "browser")]
    # token de outro tipo de dispositivo nunca chega ao núcleo
    ctx.runs.clear()
    resp = asyncio.run(handler(FakeReq({"mensagem": "oi"}, {"origin": EXT, "authorization": "Bearer " + desktop})))
    assert resp.status_code == 401 and ctx.runs == []


def test_register_com_declaracao_recusada_fica_sem_backend(cr, env):
    store, hub, browser, _ = env
    ctx = CtxComApi(recusa=True)
    cr.register(ctx, lambda: hub)
    resp = asyncio.run(ctx.http[0][1](FakeReq({"mensagem": "oi"}, {"origin": EXT, "authorization": "Bearer " + browser})))
    assert resp.status_code == 501


def test_o_id_do_dispositivo_vem_da_autenticacao_e_nunca_do_corpo(cr, env):
    store, hub, browser, _ = env
    ctx = CtxComApi()
    cr.register(ctx, lambda: hub)
    handler = ctx.http[0][1]
    real = store.authenticate_token(browser, "1.1.1.1", "browser")["device"]["device_id"]
    body = {"mensagem": "oi", "device_id": "outro-dispositivo", "dispositivo": "x", "conversa": "alheia"}
    resp = asyncio.run(handler(FakeReq(body, {"origin": EXT, "authorization": "Bearer " + browser})))
    sse_text(resp)
    assert ctx.ids[-1] == (real, "navegador")
    assert ctx.ids == [(real, "navegador")]



@pytest.mark.parametrize("terminal", ["done", "error"])
def test_o_stream_fecha_o_gerador_do_backend_ao_receber_o_evento_terminal(cr, env, terminal):
    """O `break`/`return` do stream não basta: o gerador do núcleo (que revoga a credencial) tem de ser fechado."""
    store, hub, browser, _ = env
    estado = {"fechado": False}

    class Fecha:
        async def turn(self, session_key, text, context, new, allowed_tool_prefix, principal_kind="browser",
                       device_id=""):
            try:
                yield {"type": "delta", "text": "a"}
                yield {"type": terminal, "message": "x"}
                yield {"type": "delta", "text": "nunca chega"}
            finally:
                estado["fechado"] = True
    resp = call(cr, hub, Fecha(), {"mensagem": "oi"}, browser)
    out = sse_text(resp)
    assert "nunca chega" not in out and estado["fechado"] is True


def test_cliente_sse_que_some_fecha_o_gerador_do_backend(cr, env):
    store, hub, browser, _ = env
    estado = {"fechado": False}

    class Longo:
        async def turn(self, session_key, text, context, new, allowed_tool_prefix, principal_kind="browser",
                       device_id=""):
            try:
                while True:
                    yield {"type": "delta", "text": "a"}
                    await asyncio.sleep(0)
            finally:
                estado["fechado"] = True

    async def go():
        resp = call_async(cr, hub, Longo(), {"mensagem": "oi"}, browser)
        it = (await resp).body_iterator
        await it.__anext__()
        await it.__anext__()
        await it.aclose()                                       # o servidor fecha o stream quando o cliente desconecta
        return estado["fechado"]
    assert asyncio.run(go()) is True


def call_async(cr, hub, backend, body, token):
    handler = cr.make_handler(lambda: hub, backend, None)
    return handler(FakeReq(body, {"origin": EXT, "authorization": "Bearer " + token}))
