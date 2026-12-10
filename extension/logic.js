// Lógica pura da extensão (sem chrome.*), para poder testar com Node.
// Carregada no service worker via importScripts e no popup via <script>.
(function (raiz) {
  "use strict";

  const NOME_GRUPO = "CORTEX";

  // Texto de botão/link que indica ação irreversível. Pega o radical, para
  // "Pagar agora", "Excluir conta", "Enviar mensagem", "Delete", "Pay now".
  const RE_SENSIVEL =
    /(^|[^a-zà-ú])(enviar|envio|pagar|pagamento|comprar|compra|excluir|apagar|remover|aprovar|confirmar|finalizar|transferir|submit|send|delete|remove|pay|payment|purchase|buy|checkout|confirm|approve)([^a-zà-ú]|$)/i;

  // Domínios de banco, pagamento e e-mail. Heurística: serve para AVISAR, não
  // para decidir segurança. Casa o domínio exato ou qualquer subdomínio.
  const DOMINIOS_FINANCEIROS = [
    "paypal.com", "paypal.me", "mercadopago.com.br", "mercadopago.com", "pagseguro.uol.com.br",
    "pagbank.com.br", "picpay.com", "stripe.com", "wise.com", "pix.bcb.gov.br",
    "itau.com.br", "bradesco.com.br", "bancobrasil.com.br", "bb.com.br", "caixa.gov.br",
    "santander.com.br", "nubank.com.br", "inter.co", "bancointer.com.br", "c6bank.com.br",
    "btgpactual.com", "sicredi.com.br", "sicoob.com.br", "banrisul.com.br", "original.com.br",
    "safra.com.br", "xpi.com.br", "rico.com.vc", "bancodaycoval.com.br", "neon.com.br",
    "mail.google.com", "outlook.live.com", "outlook.office.com", "outlook.office365.com",
    "mail.yahoo.com", "mail.proton.me", "proton.me", "mail.uol.com.br", "webmail.uol.com.br",
    "mail.zoho.com", "icloud.com",
  ];
  // Palavras no host que também indicam banco/pagamento/e-mail.
  const RE_HOST_FINANCEIRO = /(^|[.-])(banco|bank|netbanking|internetbanking)/i;
  const RE_PATH_FINANCEIRO = /\/(checkout|payment|pagamento|pagar|billing|internetbanking)(\/|$|\?)/i;

  function hostDe(url) {
    try {
      return new URL(url).hostname.toLowerCase();
    } catch (e) {
      return "";
    }
  }

  function eHttp(url) {
    try {
      const u = new URL(url);
      return (u.protocol === "http:" || u.protocol === "https:") && !!u.hostname;
    } catch (e) {
      return false;
    }
  }

  // Devolve "financeiro" | "email" | null (para a mensagem do aviso).
  function tipoDeRisco(url) {
    const host = hostDe(url);
    if (!host) return null;
    const emails = ["mail.google.com", "outlook.live.com", "outlook.office.com", "outlook.office365.com",
      "mail.yahoo.com", "mail.proton.me", "proton.me", "mail.uol.com.br", "webmail.uol.com.br", "mail.zoho.com"];
    const casa = (lista) => lista.some((d) => host === d || host.endsWith("." + d));
    if (casa(emails) || /(^|[.-])webmail([.-]|$)/.test(host)) return "email";
    if (casa(DOMINIOS_FINANCEIROS) || RE_HOST_FINANCEIRO.test(host)) return "financeiro";
    try {
      if (RE_PATH_FINANCEIRO.test(new URL(url).pathname + "/")) return "financeiro";
    } catch (e) {
      /* url inválida: sem risco extra */
    }
    return null;
  }

  function eDominioFinanceiro(url) {
    return tipoDeRisco(url) !== null;
  }

  function textoSensivel(texto) {
    return RE_SENSIVEL.test(String(texto || ""));
  }

  // d = descritor devolvido pelo content script: {tag, type, role, text, in_form, href}
  // Clique é sensível se: botão/link com texto de ação irreversível, ou envio de formulário.
  function cliqueSensivel(d) {
    if (!d) return false;
    const tag = String(d.tag || "").toLowerCase();
    const tipo = String(d.type || "").toLowerCase();
    const ehBotao = tag === "button" || tag === "a" || tag === "input" || d.role === "button" || d.role === "link";
    if (ehBotao && textoSensivel(d.text)) return true;
    if (tipo === "submit" || tipo === "image") return true; // envia o formulário
    if (tag === "button" && d.in_form && (tipo === "" || tipo === "submit")) return true; // botão padrão de form é submit
    return false;
  }

  function digitacaoSensivel(d, submit) {
    if (!d) return false;
    if (String(d.type || "").toLowerCase() === "password") return true;
    return submit === true; // digitar e enviar o formulário
  }

  function descreverAcao(op, d, host) {
    const onde = host ? " em " + host : "";
    if (op === "tab_type") {
      if (d && String(d.type || "").toLowerCase() === "password") return "Digitar em campo de SENHA" + onde;
      return "Digitar e enviar o formulário" + onde;
    }
    if (op === "tab_click") {
      const rotulo = d && d.text ? ' "' + String(d.text).slice(0, 80) + '"' : "";
      return "Clicar em" + rotulo + onde;
    }
    if (op === "tab_navigate" || op === "tab_open") return "Abrir página de banco, pagamento ou e-mail" + onde;
    return "Ação sensível" + onde;
  }

  // Redimensiona mantendo proporção, sem ampliar.
  function escalaPara(largura, altura, maximo) {
    const maior = Math.max(largura, altura);
    if (maior <= maximo) return { width: largura, height: altura };
    const f = maximo / maior;
    return { width: Math.max(1, Math.round(largura * f)), height: Math.max(1, Math.round(altura * f)) };
  }

  // Ações pendentes de confirmação: presas à aba e ao elemento, com validade.
  const VALIDADE_PENDENTE_MS = 120000;
  const MAX_PENDENTES = 8;

  function criarPendentes(agora) {
    const mapa = new Map();
    let seq = 0;
    const relogio = agora || Date.now;
    function limpar() {
      const t = relogio();
      for (const [id, p] of mapa) if (p.expira <= t) mapa.delete(id);
    }
    return {
      criar(dados) {
        limpar();
        if (mapa.size >= MAX_PENDENTES) {
          const primeiro = mapa.keys().next().value;
          mapa.delete(primeiro);
        }
        seq += 1;
        const id = "pend-" + seq + "-" + Math.floor(Math.random() * 1e9).toString(36);
        mapa.set(id, Object.assign({}, dados, { expira: relogio() + VALIDADE_PENDENTE_MS }));
        return id;
      },
      // Consome: cada pendência só vale uma vez.
      pegar(id) {
        limpar();
        const p = mapa.get(id);
        mapa.delete(id);
        return p || null;
      },
      // Consulta sem consumir (o modo direto precisa saber a aba antes de perguntar ao usuário).
      espiar(id) {
        limpar();
        return mapa.get(id) || null;
      },
      descartarDaAba(tabId) {
        for (const [id, p] of mapa) if (p.tab_id === tabId) mapa.delete(id);
      },
      tamanho() {
        limpar();
        return mapa.size;
      },
    };
  }

  const api = {
    NOME_GRUPO, textoSensivel, cliqueSensivel, digitacaoSensivel, descreverAcao,
    tipoDeRisco, eDominioFinanceiro, eHttp, hostDe, escalaPara, criarPendentes,
    VALIDADE_PENDENTE_MS,
  };
  if (typeof module !== "undefined" && module.exports) module.exports = api;
  raiz.CortexLogic = api;
})(typeof self !== "undefined" ? self : globalThis);
