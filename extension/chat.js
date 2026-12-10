// Lógica pura do chat do painel lateral (sem chrome.*), testável com Node.
// Carregada no painel por <script>. Nada aqui lê token nem faz rede: quem faz fetch é o sidepanel.js.
(function (raiz) {
  "use strict";

  const CAMINHO_CHAT = "/ext/computador-local/chat";
  const MAX_TEXTO = 4000; // mensagem do usuário (o servidor também corta)
  const MAX_HISTORICO = 40; // mensagens guardadas localmente
  const MAX_TEXTO_HISTORICO = 6000;
  const MAX_GRUPO_ENVIADO = 20;

  // Endereço do chat a partir do servidor guardado no pareamento (já normalizado como origem https).
  function urlDoChat(servidor) {
    try {
      const u = new URL(String(servidor || ""));
      const local = u.hostname === "localhost" || u.hostname === "127.0.0.1";
      if (u.protocol !== "https:" && !(local && u.protocol === "http:")) return null;
      if (u.username || u.password) return null;
      return u.origin + u.pathname.replace(/\/+$/, "") + CAMINHO_CHAT;
    } catch (e) {
      return null;
    }
  }

  function validarTexto(t) {
    const s = String(t == null ? "" : t).trim();
    if (!s) return { ok: false, erro: "Escreva uma mensagem." };
    if (s.length > MAX_TEXTO) return { ok: false, erro: "Mensagem longa demais (máximo " + MAX_TEXTO + " caracteres)." };
    return { ok: true, texto: s };
  }

  function hostDe(url) {
    try {
      return new URL(url).hostname.toLowerCase();
    } catch (e) {
      return "";
    }
  }

  // Contexto enviado ao servidor: título e host (nunca a URL completa, que pode ter token na query).
  // A aba ativa só vai com detalhes se estiver no grupo CORTEX; fora dele o servidor recebe só o aviso.
  function montarContexto(ativa, grupo) {
    const lista = (grupo || []).slice(0, MAX_GRUPO_ENVIADO).map((a) => ({
      tab_id: a.tab_id,
      titulo: String(a.title || "").slice(0, 120),
      host: hostDe(a.url),
    }));
    let aba = null;
    if (ativa) {
      aba = ativa.no_grupo
        ? { tab_id: ativa.id, titulo: String(ativa.title || "").slice(0, 120), host: hostDe(ativa.url), no_grupo: true }
        : { no_grupo: false };
    }
    return { aba_ativa: aba, grupo: lista };
  }

  function montarPedido(texto, contexto, nova) {
    return { mensagem: texto, contexto: contexto || { aba_ativa: null, grupo: [] }, nova: nova === true };
  }

  // Parser incremental de SSE: alimente com pedaços de texto; chama onEvento({evento, dados}) por evento completo.
  function criarParserSSE(onEvento) {
    let buf = "";
    function despachar(bloco) {
      let evento = "message";
      const dados = [];
      for (const linha of bloco.split("\n")) {
        if (!linha || linha.startsWith(":")) continue;
        const i = linha.indexOf(":");
        const campo = i === -1 ? linha : linha.slice(0, i);
        let valor = i === -1 ? "" : linha.slice(i + 1);
        if (valor.startsWith(" ")) valor = valor.slice(1);
        if (campo === "event") evento = valor;
        else if (campo === "data") dados.push(valor);
      }
      if (!dados.length) return;
      let obj;
      try {
        obj = JSON.parse(dados.join("\n"));
      } catch (e) {
        return; // quadro malformado é ignorado, nunca derruba o chat
      }
      if (obj && typeof obj === "object") onEvento({ evento, dados: obj });
    }
    return {
      alimentar(pedaco) {
        buf += String(pedaco).replace(/\r\n/g, "\n");
        let i;
        while ((i = buf.indexOf("\n\n")) !== -1) {
          const bloco = buf.slice(0, i);
          buf = buf.slice(i + 2);
          despachar(bloco);
        }
        if (buf.length > 200000) buf = ""; // proteção contra fluxo sem fim de quadro
      },
      fechar() {
        if (buf.trim()) despachar(buf);
        buf = "";
      },
    };
  }

  // Mensagem em pt-BR para o que o servidor respondeu antes do stream começar.
  function erroHttp(status, codigo) {
    if (codigo === "token_revoked") {
      return { codigo: "revogado", indisponivel: false, texto: "Este navegador foi desconectado no painel do Cortex. Pareie de novo nos ajustes." };
    }
    if (status === 401 || status === 403 || codigo === "token_invalid") {
      return { codigo: "nao_autorizado", indisponivel: false, texto: "O servidor não reconheceu este navegador. Pareie de novo nos ajustes." };
    }
    if (status === 404 || status === 501 || codigo === "chat_indisponivel") {
      return { codigo: "chat_indisponivel", indisponivel: true, texto: "O servidor do Cortex ainda não habilitou o chat da extensão." };
    }
    if (status === 429) return { codigo: "limite", indisponivel: false, texto: "Muitas mensagens em pouco tempo. Aguarde um instante." };
    if (status === 413) return { codigo: "grande", indisponivel: false, texto: "Mensagem grande demais." };
    if (status === 409) return { codigo: "ocupado", indisponivel: false, texto: "O Cortex ainda está respondendo a mensagem anterior." };
    if (status >= 500) return { codigo: "servidor", indisponivel: false, texto: "O servidor falhou ao responder. Tente de novo em instantes." };
    return { codigo: "erro", indisponivel: false, texto: "Não foi possível falar com o Cortex (código " + status + ")." };
  }

  // Histórico local: só texto, limitado em quantidade e tamanho.
  function acrescentarHistorico(lista, papel, texto) {
    if (papel !== "eu" && papel !== "cortex" && papel !== "sistema") return lista || [];
    const nova = (lista || []).concat([{ papel, texto: String(texto || "").slice(0, MAX_TEXTO_HISTORICO), em: Date.now() }]);
    return nova.slice(-MAX_HISTORICO);
  }

  // Simulação: gera eventos no mesmo formato do servidor, sem rede. Serve para testar o painel.
  function simularEventos(texto, contexto) {
    const t = String(texto || "").toLowerCase();
    const ev = [];
    const ativa = contexto && contexto.aba_ativa;
    const grupo = (contexto && contexto.grupo) || [];
    ev.push({ evento: "inicio", dados: { simulado: true } });
    if (/(leia|ler|resum)/.test(t)) {
      ev.push({ evento: "ferramenta", dados: { nome: "browser_ler_pagina" } });
      ev.push({
        evento: "delta",
        dados: { texto: ativa && ativa.no_grupo
          ? "[SIMULAÇÃO] Eu leria a aba \"" + ativa.titulo + "\" (" + ativa.host + ") e resumiria o conteúdo aqui."
          : "[SIMULAÇÃO] A aba atual não está no grupo CORTEX, então eu não poderia lê-la. Libere a aba primeiro." },
      });
    } else if (/(clique|clicar)/.test(t)) {
      ev.push({ evento: "ferramenta", dados: { nome: "browser_clicar" } });
      ev.push({ evento: "delta", dados: { texto: "[SIMULAÇÃO] Eu clicaria no elemento pedido. Ações sensíveis pedem a sua confirmação." } });
    } else if (/(abr[ae]|nova aba)/.test(t)) {
      ev.push({ evento: "ferramenta", dados: { nome: "browser_abrir_aba" } });
      ev.push({ evento: "delta", dados: { texto: "[SIMULAÇÃO] Eu abriria o endereço numa nova aba dentro do grupo CORTEX." } });
    } else {
      ev.push({
        evento: "delta",
        dados: { texto: "[SIMULAÇÃO] Recebi: \"" + String(texto || "").slice(0, 200) + "\". O grupo CORTEX tem " + grupo.length + " aba(s). Nada foi enviado ao servidor." },
      });
    }
    ev.push({ evento: "fim", dados: {} });
    return ev;
  }

  const api = {
    CAMINHO_CHAT, MAX_TEXTO, MAX_HISTORICO, urlDoChat, validarTexto, hostDe, montarContexto, montarPedido,
    criarParserSSE, erroHttp, acrescentarHistorico, simularEventos,
  };
  raiz.CortexChat = api;
  if (typeof module !== "undefined" && module.exports) module.exports = api;
})(typeof self !== "undefined" ? self : globalThis);
