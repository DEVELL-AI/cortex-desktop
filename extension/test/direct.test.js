"use strict";
const test = require("node:test");
const assert = require("node:assert/strict");
const D = require("../direct.js");
const L = require("../logic.js");

test("urlDoServidor: padrão, esquemas e rejeições", () => {
  assert.equal(D.urlDoServidor("https://cortex.loginx.tech").url, "wss://cortex.loginx.tech/desktop");
  assert.equal(D.urlDoServidor("cortex.loginx.tech/").url, "wss://cortex.loginx.tech/desktop");
  assert.equal(D.urlDoServidor("wss://x.example/desktop").url, "wss://x.example/desktop");
  assert.equal(D.urlDoServidor("https://x.example:8443/base/").url, "wss://x.example:8443/base/desktop");
  assert.equal(D.urlDoServidor("http://127.0.0.1:7778").url, "ws://127.0.0.1:7778/desktop");
  assert.equal(D.urlDoServidor("https://cortex.loginx.tech").padraoPermissao, "https://cortex.loginx.tech/*");
  assert.equal(D.urlDoServidor("http://cortex.loginx.tech").ok, false); // sem TLS fora de localhost
  assert.equal(D.urlDoServidor("ws://exemplo.com").ok, false);
  assert.equal(D.urlDoServidor("ftp://x").ok, false);
  assert.equal(D.urlDoServidor("https://user:senha@x.example").ok, false);
  assert.equal(D.urlDoServidor("").ok, false);
  assert.equal(D.urlDoServidor("https://").ok, false);
  const q = D.urlDoServidor("https://x.example/?a=1#b");
  assert.equal(q.url, "wss://x.example/desktop"); // sem query nem hash
});

test("normalizarCodigo e tokenValido", () => {
  assert.equal(D.normalizarCodigo(" abcd-2345 "), "ABCD-2345");
  assert.equal(D.normalizarCodigo("ABCD2345"), "ABCD-2345");
  assert.equal(D.normalizarCodigo("ABCI-2345"), null); // I fora do alfabeto
  assert.equal(D.normalizarCodigo("ABC-2345"), null);
  assert.equal(D.tokenValido("a".repeat(43)), true);
  assert.equal(D.tokenValido("a".repeat(42)), false);
  assert.equal(D.tokenValido("a".repeat(42) + "!"), false);
  assert.equal(D.tokenValido(null), false);
});

test("montarHello: kind browser, só capacidades browser_*, auth exclusiva", () => {
  const h = D.montarHello({ codigo: "ABCD-2345", so: "linux", versao: "0.3.0", idioma: "pt-BR", nome: "Chrome no Linux" });
  assert.equal(h.type, "hello");
  assert.equal(h.v, 1);
  assert.match(h.id, /^[A-Za-z0-9_-]{8,64}$/);
  assert.deepEqual(h.payload.auth, { method: "pairing_code", code: "ABCD-2345" });
  assert.equal(h.payload.kind, "browser");
  assert.ok(h.payload.capabilities.length === 9 && h.payload.capabilities.every((c) => c.startsWith("browser_")));
  assert.equal(h.payload.device.locale, "pt-BR");
  const t = D.montarHello({ token: "x".repeat(43), codigo: "ABCD-2345" });
  assert.equal(t.payload.auth.method, "token");
  assert.equal("code" in t.payload.auth, false);
});

test("sistemaOperacional e nome", () => {
  assert.equal(D.sistemaOperacional("Win32", ""), "windows");
  assert.equal(D.sistemaOperacional("MacIntel", ""), "macos");
  assert.equal(D.sistemaOperacional("Linux x86_64", ""), "linux");
  assert.equal(D.sistemaOperacional("", "CrOS"), "chromeos");
  assert.equal(D.sistemaOperacional("", ""), "other");
  assert.equal(D.nomeDoDispositivo("Mozilla Edg/120", "windows"), "Edge no Windows");
});

test("lerQuadro: aceita envelope válido e descarta o resto", () => {
  const ok = JSON.stringify({ v: 1, id: "abcdefgh", type: "ping", payload: {} });
  assert.equal(D.lerQuadro(ok).ok, true);
  assert.equal(D.lerQuadro("não é json").ok, false);
  assert.equal(D.lerQuadro(JSON.stringify({ v: 2, id: "abcdefgh", type: "ping", payload: {} })).ok, false);
  assert.equal(D.lerQuadro(JSON.stringify({ v: 1, id: "x", type: "ping", payload: {} })).ok, false);
  assert.equal(D.lerQuadro(JSON.stringify({ v: 1, id: "abcdefgh", type: "ping" })).ok, false);
  assert.equal(D.lerQuadro(new ArrayBuffer(4)).ok, false);
});

test("lerRequest: só browser_*, params objeto", () => {
  const r = D.lerRequest({ tool: "browser_read", params: { tab_id: 3 } });
  assert.deepEqual([r.ok, r.op], [true, "tab_read"]);
  assert.equal(D.lerRequest({ tool: "terminal", params: {} }).codigo, "unsupported_tool");
  assert.equal(D.lerRequest({ tool: "file_read", params: {} }).codigo, "unsupported_tool");
  assert.equal(D.lerRequest({ tool: "__proto__", params: {} }).codigo, "unsupported_tool");
  assert.equal(D.lerRequest({ tool: "browser_tabs" }).codigo, "invalid_params");
  assert.equal(D.lerRequest({ tool: "browser_tabs", params: [] }).codigo, "invalid_params");
  assert.equal(D.lerRequest(null).codigo, "invalid_params");
  for (const t of D.CAPACIDADES) assert.equal(D.lerRequest({ tool: t, params: {} }).ok, true);
});

test("respostas e alvo do log (sem texto digitado nem URL completa)", () => {
  const ok = D.respostaOk("req-12345", "browser_tabs", { tabs: [] });
  assert.deepEqual([ok.type, ok.id, ok.payload.ok, ok.payload.tool], ["response", "req-12345", true, "browser_tabs"]);
  const er = D.respostaErro("req-12345", "permission_denied", "x".repeat(900));
  assert.equal(er.payload.error.message.length, 300);
  const alvo = D.alvoDoLog({ tab_id: 4, ref: "e7", text: "senha123", url: "https://banco.com/conta?x=1" }, L.hostDe);
  assert.equal(alvo, "tab:4 ref:e7 banco.com");
  assert.equal(alvo.includes("senha123"), false);
});

test("proximaEspera: exponencial com teto e variação", () => {
  assert.equal(D.proximaEspera(0, 1), 1000);
  assert.equal(D.proximaEspera(0, 0), 500);
  assert.equal(D.proximaEspera(1, 1), 2000);
  assert.equal(D.proximaEspera(3, 1), 8000);
  assert.equal(D.proximaEspera(20, 1), 60000);
  assert.ok(D.proximaEspera(20, 0) >= 30000);
});

test("máquina de estados: conexão, queda e reconexão com backoff", () => {
  const m = D.criarMaquina();
  assert.equal(m.estado, "desligado");
  m.ligar();
  assert.equal(m.estado, "conectando");
  m.aoWelcome();
  assert.equal(m.estado, "conectado");
  const d1 = m.aoFechar({ codigo: 1006 }, 1);
  assert.deepEqual([m.estado, d1.reconectar, d1.esperaMs], ["offline", true, 1000]);
  const d2 = m.aoFechar({ codigo: 1006 }, 1);
  assert.equal(d2.esperaMs, 2000);
  m.aoWelcome();
  assert.equal(m.tentativa, 0); // welcome zera o backoff
  const d3 = m.aoFechar({ codigo: 1006 }, 1);
  assert.equal(d3.esperaMs, 1000);
});

test("máquina de estados: casos finais não reconectam", () => {
  const caso = (info, estado, extra) => {
    const m = D.criarMaquina();
    m.ligar();
    const d = m.aoFechar(info, 1);
    assert.equal(m.estado, estado);
    assert.equal(d.reconectar, false);
    if (extra) for (const k of Object.keys(extra)) assert.equal(d[k], extra[k]);
  };
  caso({ codigo: 4001 }, "revogado", { apagarToken: true });
  caso({ erro: "token_revoked" }, "revogado", { apagarToken: true });
  caso({ erro: "token_invalid" }, "revogado", { apagarToken: true });
  caso({ erro: "pairing_invalid", usandoCodigo: true }, "recusado", { apagarCodigo: true });
  caso({ erro: "pairing_expired" }, "recusado", { apagarCodigo: true });
  caso({ codigo: 4401, usandoCodigo: true }, "recusado", { apagarCodigo: true });
  caso({ codigo: 4401, usandoCodigo: false }, "revogado", { apagarToken: true });
  caso({ codigo: 4009 }, "substituido");
  caso({ codigo: 4409 }, "erro");
});

test("máquina de estados: rate limit respeita o prazo pedido; desligada ignora quedas", () => {
  const m = D.criarMaquina();
  m.ligar();
  const d = m.aoFechar({ codigo: 4429, retryAposS: 120 }, 0);
  assert.equal(d.reconectar, true);
  assert.equal(d.esperaMs, 120000);
  m.desligar();
  assert.equal(m.aoFechar({ codigo: 1006 }).reconectar, false);
  assert.equal(m.estado, "desligado");
});

test("fila de confirmações: aprovar, negar, uso único", async () => {
  const f = D.criarFilaConfirmacoes();
  const a = f.adicionar({ id: "p1", tabId: 1, descricao: "Enviar formulário", host: "x.com" });
  assert.equal(f.tamanho(), 1);
  assert.deepEqual(f.listar().map((i) => i.id), ["p1"]);
  assert.equal(f.responder("p1", true), true);
  assert.equal(await a.promessa, "aprovado");
  assert.equal(f.responder("p1", true), false); // segunda resposta não vale
  const b = f.adicionar({ id: "p2", tabId: 1, descricao: "Excluir" });
  f.responder("p2", false);
  assert.equal(await b.promessa, "negado");
  assert.equal(f.tamanho(), 0);
});

test("fila de confirmações: expira em 120 s", async () => {
  let agora = 1000000;
  const f = D.criarFilaConfirmacoes({ agora: () => agora });
  const a = f.adicionar({ id: "p1", tabId: 1, descricao: "Pagar" });
  agora += 119000;
  assert.equal(f.listar()[0].restanteS, 1);
  agora += 1001;
  assert.equal(f.responder("p1", true), false); // tarde demais
  assert.equal(await a.promessa, "expirou");
  assert.equal(f.tamanho(), 0);
});

test("fila de confirmações: revogada ao sair do grupo, cancelada pelo servidor, limite", async () => {
  const f = D.criarFilaConfirmacoes({ maximo: 2 });
  const a = f.adicionar({ id: "a", tabId: 7, descricao: "x" });
  const b = f.adicionar({ id: "b", tabId: 8, descricao: "y" });
  const c = f.adicionar({ id: "c", tabId: 9, descricao: "z" });
  assert.equal(await c.promessa, "cheia");
  f.descartarDaAba(7);
  assert.equal(await a.promessa, "revogada");
  assert.equal(f.responder("a", true), false); // revogada não pode ser aprovada depois
  f.cancelar("b");
  assert.equal(await b.promessa, "cancelada");
  const dup = f.adicionar({ id: "d", tabId: 1, descricao: "q" });
  assert.equal(f.adicionar({ id: "d", tabId: 1, descricao: "q" }).id, "d");
  assert.equal(await f.adicionar({ id: "d", tabId: 1, descricao: "q" }).promessa, "cheia"); // id repetido
  f.descartarTodas();
  assert.equal(await dup.promessa, "cancelada");
});

test("erroDoDesfecho traduz para códigos do protocolo", () => {
  assert.equal(D.erroDoDesfecho("negado").codigo, "user_declined");
  assert.equal(D.erroDoDesfecho("expirou").codigo, "user_declined");
  assert.equal(D.erroDoDesfecho("revogada").codigo, "permission_denied");
  assert.equal(D.erroDoDesfecho("cancelada").codigo, "cancelled");
});

test("pendentes.espiar não consome; pegar consome", () => {
  const p = L.criarPendentes();
  const id = p.criar({ tab_id: 5, op: "tab_click" });
  assert.equal(p.espiar(id).tab_id, 5);
  assert.equal(p.espiar(id).tab_id, 5);
  assert.ok(p.pegar(id));
  assert.equal(p.espiar(id), null);
});

test("servidor com prefixo de dispositivo mantém o caminho no websocket e no chat", () => {
  const r = D.urlDoServidor("cortex.devell.com.br/_dispositivo/u1");
  assert.equal(r.ok, true);
  assert.equal(r.url, "wss://cortex.devell.com.br/_dispositivo/u1/desktop");
  assert.equal(r.base, "https://cortex.devell.com.br/_dispositivo/u1");
  const C = require("../chat.js");
  assert.equal(C.urlDoChat(r.base), "https://cortex.devell.com.br/_dispositivo/u1/ext/computador-local/chat");
  assert.equal(D.urlDoServidor("cortex.loginx.tech").base, "https://cortex.loginx.tech");
});
