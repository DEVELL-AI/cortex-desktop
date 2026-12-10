// Testes da lógica pura da extensão. Rodar: node --test extension/test
"use strict";
const test = require("node:test");
const assert = require("node:assert/strict");
const L = require("../logic.js");

test("texto sensível: palavras da regra do produto", () => {
  for (const t of ["Enviar", "Pagar agora", "Comprar", "Excluir conta", "Apagar", "Remover item", "Aprovar", "Confirmar pedido", "Submit", "Delete", "Pay now"]) {
    assert.equal(L.textoSensivel(t), true, t);
  }
});

test("texto comum não é sensível", () => {
  for (const t of ["Entrar", "Ver detalhes", "Próxima página", "Pesquisar", "Enviarei depois", "", null, undefined]) {
    assert.equal(L.textoSensivel(t), false, String(t));
  }
});

test("clique: botão com texto de ação e envio de formulário", () => {
  assert.equal(L.cliqueSensivel({ tag: "button", type: "button", text: "Pagar", in_form: false }), true);
  assert.equal(L.cliqueSensivel({ tag: "a", type: "", text: "Excluir", role: "" }), true);
  assert.equal(L.cliqueSensivel({ tag: "input", type: "submit", text: "OK" }), true);
  assert.equal(L.cliqueSensivel({ tag: "button", type: "submit", text: "Ir", in_form: true }), true);
  assert.equal(L.cliqueSensivel({ tag: "button", type: "button", text: "Abrir menu", in_form: true }), false);
  assert.equal(L.cliqueSensivel({ tag: "a", type: "", text: "Ver mais" }), false);
  assert.equal(L.cliqueSensivel(null), false);
});

test("digitação: senha e envio de formulário são sensíveis", () => {
  assert.equal(L.digitacaoSensivel({ type: "password" }, false), true);
  assert.equal(L.digitacaoSensivel({ type: "PASSWORD" }, false), true);
  assert.equal(L.digitacaoSensivel({ type: "text" }, true), true);
  assert.equal(L.digitacaoSensivel({ type: "text" }, false), false);
  assert.equal(L.digitacaoSensivel({ type: "email" }, undefined), false);
});

test("domínio financeiro e e-mail", () => {
  const casos = [
    ["https://www.itau.com.br/conta", "financeiro"],
    ["https://internetbanking.caixa.gov.br/", "financeiro"],
    ["https://www.paypal.com/br", "financeiro"],
    ["https://nubank.com.br", "financeiro"],
    ["https://mail.google.com/mail/u/0/", "email"],
    ["https://outlook.office.com/mail", "email"],
    ["https://webmail.empresa.com.br/", "email"],
    ["https://loja.exemplo.com.br/checkout/pagamento", "financeiro"],
    ["https://www.bancoexemplo.com.br/", "financeiro"],
  ];
  for (const [url, tipo] of casos) assert.equal(L.tipoDeRisco(url), tipo, url);
  for (const url of ["https://exemplo.com", "https://pasdechat.com.br/tickets", "https://notpaypal.com.evil.test/x", "lixo", ""]) {
    assert.equal(L.tipoDeRisco(url), null, url);
  }
  assert.equal(L.eDominioFinanceiro("https://mail.google.com"), true);
  assert.equal(L.eDominioFinanceiro("https://exemplo.com"), false);
});

test("só http e https", () => {
  assert.equal(L.eHttp("https://a.com"), true);
  assert.equal(L.eHttp("http://a.com/x"), true);
  for (const u of ["javascript:alert(1)", "file:///etc/passwd", "chrome://settings", "data:text/html,x", "", "a.com"]) {
    assert.equal(L.eHttp(u), false, u);
  }
});

test("escala da captura mantém proporção e não amplia", () => {
  assert.deepEqual(L.escalaPara(2560, 1280, 1280), { width: 1280, height: 640 });
  assert.deepEqual(L.escalaPara(800, 600, 1280), { width: 800, height: 600 });
  assert.deepEqual(L.escalaPara(1000, 3000, 1000), { width: 333, height: 1000 });
});

test("pendências: uso único, validade e descarte por aba", () => {
  let agora = 1000;
  const p = L.criarPendentes(() => agora);
  const id = p.criar({ tab_id: 7, op: "tab_click" });
  assert.equal(p.pegar(id).tab_id, 7);
  assert.equal(p.pegar(id), null, "só vale uma vez");
  const id2 = p.criar({ tab_id: 7 });
  agora += L.VALIDADE_PENDENTE_MS + 1;
  assert.equal(p.pegar(id2), null, "expirou");
  const a = p.criar({ tab_id: 1 });
  const b = p.criar({ tab_id: 2 });
  p.descartarDaAba(1);
  assert.equal(p.pegar(a), null);
  assert.ok(p.pegar(b));
  assert.equal(p.pegar("pend-inexistente"), null);
});

test("pendências: limite de itens simultâneos", () => {
  const p = L.criarPendentes(() => 0);
  for (let i = 0; i < 20; i++) p.criar({ tab_id: i });
  assert.ok(p.tamanho() <= 8);
});

test("descrição da ação cita o host e nunca o texto digitado", () => {
  assert.match(L.descreverAcao("tab_click", { text: "Pagar" }, "loja.com"), /Pagar.*loja\.com/);
  assert.match(L.descreverAcao("tab_type", { type: "password" }, "x.com"), /SENHA/);
  assert.doesNotMatch(L.descreverAcao("tab_type", { type: "text", text: "segredo" }, "x.com"), /segredo/);
});
