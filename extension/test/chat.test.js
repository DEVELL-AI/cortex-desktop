"use strict";
const test = require("node:test");
const assert = require("node:assert/strict");
const fs = require("node:fs");
const path = require("node:path");
const C = require("../chat.js");

test("urlDoChat: https, localhost http, rejeições", () => {
  assert.equal(C.urlDoChat("https://cortex.loginx.tech"), "https://cortex.loginx.tech/ext/computador-local/chat");
  assert.equal(C.urlDoChat("http://127.0.0.1:7778"), "http://127.0.0.1:7778/ext/computador-local/chat");
  assert.equal(C.urlDoChat("http://cortex.loginx.tech"), null);
  assert.equal(C.urlDoChat("https://u:p@x.example"), null);
  assert.equal(C.urlDoChat(""), null);
  assert.equal(C.urlDoChat("lixo"), null);
});

test("validarTexto", () => {
  assert.equal(C.validarTexto("  oi ").texto, "oi");
  assert.equal(C.validarTexto("   ").ok, false);
  assert.equal(C.validarTexto("x".repeat(C.MAX_TEXTO + 1)).ok, false);
  assert.equal(C.validarTexto(null).ok, false);
});

test("montarContexto: só host (sem URL), aba fora do grupo não vaza título", () => {
  const grupo = [{ tab_id: 1, title: "A", url: "https://a.com/x?token=segredo" }];
  const dentro = C.montarContexto({ id: 1, title: "A", url: "https://a.com/x?token=segredo", no_grupo: true }, grupo);
  assert.deepEqual(dentro.aba_ativa, { tab_id: 1, titulo: "A", host: "a.com", no_grupo: true });
  assert.equal(JSON.stringify(dentro).includes("segredo"), false);
  const fora = C.montarContexto({ id: 9, title: "Banco", url: "https://b.com", no_grupo: false }, grupo);
  assert.deepEqual(fora.aba_ativa, { no_grupo: false });
  assert.equal(C.montarContexto(null, []).aba_ativa, null);
  assert.equal(C.montarContexto(null, new Array(50).fill({ tab_id: 1, url: "" })).grupo.length, 20);
});

test("montarPedido", () => {
  assert.deepEqual(C.montarPedido("oi", null, true), { mensagem: "oi", contexto: { aba_ativa: null, grupo: [] }, nova: true });
  assert.equal(C.montarPedido("oi", null, "sim").nova, false);
});

test("parser SSE: pedaços partidos, CRLF, quadro ruim, fim sem linha em branco", () => {
  const got = [];
  const p = C.criarParserSSE((e) => got.push(e));
  p.alimentar("event: delta\ndata: {\"tex");
  p.alimentar("to\":\"Olá\"}\n\n: comentario\n\nevent: ferramenta\r\ndata: {\"nome\":\"browser_abas\"}\r\n\n");
  p.alimentar("event: delta\ndata: {quebrado\n\n");
  p.alimentar("event: fim\ndata: {}");
  assert.equal(got.length, 2);
  p.fechar();
  assert.deepEqual(got.map((e) => e.evento), ["delta", "ferramenta", "fim"]);
  assert.equal(got[0].dados.texto, "Olá");
});

test("erroHttp em pt-BR e indisponibilidade", () => {
  assert.equal(C.erroHttp(501, "chat_indisponivel").indisponivel, true);
  assert.equal(C.erroHttp(404).indisponivel, true);
  assert.equal(C.erroHttp(401, "token_revoked").codigo, "revogado");
  assert.equal(C.erroHttp(401).codigo, "nao_autorizado");
  assert.equal(C.erroHttp(429).codigo, "limite");
  assert.equal(C.erroHttp(409).codigo, "ocupado");
  assert.equal(C.erroHttp(502).codigo, "servidor");
  for (const s of [401, 404, 409, 413, 429, 500, 418]) assert.match(C.erroHttp(s).texto, /[a-zà-ú]/i);
});

test("histórico: limite, truncamento e papel inválido", () => {
  let h = [];
  for (let i = 0; i < 60; i++) h = C.acrescentarHistorico(h, "eu", "m" + i);
  assert.equal(h.length, C.MAX_HISTORICO);
  assert.equal(h[h.length - 1].texto, "m59");
  assert.equal(C.acrescentarHistorico(h, "hacker", "x").length, h.length);
  assert.equal(C.acrescentarHistorico([], "cortex", "z".repeat(9000))[0].texto.length, 6000);
});

test("simulação: eventos no formato do servidor e aviso de aba fora do grupo", () => {
  const ctx = C.montarContexto({ id: 1, title: "Loja", url: "https://loja.com", no_grupo: true }, []);
  const ev = C.simularEventos("leia esta página", ctx);
  assert.equal(ev[0].evento, "inicio");
  assert.equal(ev[ev.length - 1].evento, "fim");
  assert.ok(ev.some((e) => e.evento === "ferramenta" && e.dados.nome === "browser_ler_pagina"));
  assert.match(ev.find((e) => e.evento === "delta").dados.texto, /SIMULAÇÃO.*Loja/);
  const fora = C.simularEventos("leia", C.montarContexto({ id: 2, url: "https://x.com", no_grupo: false }, []));
  assert.match(fora.find((e) => e.evento === "delta").dados.texto, /não está no grupo/);
  assert.ok(C.simularEventos("clique em Entrar", ctx).some((e) => e.dados.nome === "browser_clicar"));
  assert.ok(C.simularEventos("abra o site", ctx).some((e) => e.dados.nome === "browser_abrir_aba"));
});

test("manifest 0.3.3: side_panel, permissão e arquivos existem", () => {
  const dir = path.join(__dirname, "..");
  const m = JSON.parse(fs.readFileSync(path.join(dir, "manifest.json"), "utf8"));
  assert.equal(m.version, "0.3.3");
  assert.ok(m.permissions.includes("sidePanel"));
  assert.equal(m.side_panel.default_path, "sidepanel.html");
  for (const f of ["sidepanel.html", "sidepanel.js", "sidepanel.css", "chat.js"]) assert.ok(fs.existsSync(path.join(dir, f)), f);
  const html = fs.readFileSync(path.join(dir, "sidepanel.html"), "utf8");
  assert.equal(/<script(?![^>]*\ssrc=)/.test(html), false, "sem script inline (CSP)");
  assert.equal(/javis|jarvis/i.test(html + fs.readFileSync(path.join(dir, "sidepanel.js"), "utf8")), false);
});
