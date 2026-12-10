// Lógica pura do MODO DIRETO (extensão <-> servidor Cortex), sem chrome.*, para testar com Node.
// Carregada no service worker via importScripts e nas páginas da extensão via <script>.
// Protocolo: cortex-desktop.v1 (protocol/PROTOCOL.md). Aqui a extensão é um dispositivo kind="browser".
(function (raiz) {
  "use strict";

  const VERSAO_PROTOCOLO = 1;
  const SUBPROTOCOLO = "cortex-desktop.v1";
  const CAMINHO = "/desktop";
  const SERVIDOR_PADRAO = ""; // sem servidor fixo: cada ambiente (Cortex, Wash, Jarvis, Yaya...) tem o seu endereço
  const MAX_QUADRO_BYTES = 2 * 1024 * 1024;
  const VALIDADE_CONFIRMACAO_MS = 120000;
  const MAX_CONFIRMACOES = 8;
  const ESPERA_MIN_MS = 1000;
  const ESPERA_MAX_MS = 60000;

  // Ferramenta do protocolo -> operação interna da extensão (mesmas da ponte local).
  const OP_DA_FERRAMENTA = {
    browser_tabs: "tabs_list",
    browser_read: "tab_read",
    browser_click: "tab_click",
    browser_type: "tab_type",
    browser_scroll: "tab_scroll",
    browser_navigate: "tab_navigate",
    browser_open: "tab_open",
    browser_screenshot: "tab_screenshot",
    browser_close: "tab_close",
  };
  const CAPACIDADES = Object.keys(OP_DA_FERRAMENTA);

  // ---------- URL do servidor ----------

  function hostLocal(host) {
    return host === "localhost" || host === "127.0.0.1" || host === "[::1]";
  }

  // "cortex.loginx.tech", "https://cortex.loginx.tech/", "wss://x/desktop" -> {ok, url, origem, padrao, host, seguro}
  // Regras: wss é o normal; ws só para máquina local (depuração); nunca credenciais na URL; sem query nem hash.
  function urlDoServidor(entrada) {
    let texto = String(entrada == null ? "" : entrada).trim();
    if (!texto) return { ok: false, erro: "Informe o endereço do servidor." };
    if (texto.length > 300) return { ok: false, erro: "Endereço longo demais." };
    if (!/^[a-z][a-z0-9+.-]*:\/\//i.test(texto)) texto = "https://" + texto;
    let u;
    try {
      u = new URL(texto);
    } catch (e) {
      return { ok: false, erro: "Endereço inválido." };
    }
    const esquema = u.protocol.slice(0, -1).toLowerCase();
    if (!["https", "http", "wss", "ws"].includes(esquema)) {
      return { ok: false, erro: "Use um endereço https:// (ou wss://)." };
    }
    if (u.username || u.password) return { ok: false, erro: "Não coloque usuário ou senha no endereço." };
    if (!u.hostname) return { ok: false, erro: "Endereço sem servidor." };
    const local = hostLocal(u.hostname);
    const claro = esquema === "http" || esquema === "ws";
    if (claro && !local) return { ok: false, erro: "Conexão sem TLS só é aceita para localhost. Use https://." };
    let caminho = u.pathname.replace(/\/+$/, "");
    if (!caminho.endsWith(CAMINHO)) caminho += CAMINHO;
    const ws = claro ? "ws" : "wss";
    const http = claro ? "http" : "https";
    return {
      ok: true,
      url: ws + "://" + u.host + caminho,
      origem: http + "://" + u.host,
      base: http + "://" + u.host + caminho.slice(0, caminho.length - CAMINHO.length), // origem + prefixo (ex.: /_dispositivo/u1)
      padraoPermissao: http + "://" + u.hostname + "/*",
      host: u.hostname,
      seguro: !claro,
    };
  }

  // Código de pareamento: XXXX-XXXX, alfabeto sem I e O, aceita minúsculas e espaços.
  const RE_CODIGO = /^[A-HJ-NP-Z2-9]{4}-[A-HJ-NP-Z2-9]{4}$/;
  function normalizarCodigo(entrada) {
    let c = String(entrada == null ? "" : entrada).trim().toUpperCase().replace(/\s+/g, "");
    if (/^[A-HJ-NP-Z2-9]{8}$/.test(c)) c = c.slice(0, 4) + "-" + c.slice(4);
    return RE_CODIGO.test(c) ? c : null;
  }

  const RE_TOKEN = /^[A-Za-z0-9_-]{43}$/;
  function tokenValido(t) {
    return typeof t === "string" && RE_TOKEN.test(t);
  }

  // ---------- mensagens ----------

  const ALFABETO_ID = "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789_-";
  function novoId(aleatorio) {
    const r = aleatorio || Math.random;
    let s = "";
    for (let i = 0; i < 16; i++) s += ALFABETO_ID[Math.floor(r() * ALFABETO_ID.length) % ALFABETO_ID.length];
    return s;
  }

  function envelope(tipo, payload, id, aleatorio) {
    return { v: VERSAO_PROTOCOLO, id: id || novoId(aleatorio), type: tipo, payload: payload || {} };
  }

  function sistemaOperacional(plataforma, ua) {
    const t = (String(plataforma || "") + " " + String(ua || "")).toLowerCase();
    if (/cros/.test(t)) return "chromeos";
    if (/mac/.test(t)) return "macos";
    if (/win/.test(t)) return "windows";
    if (/linux|x11/.test(t)) return "linux";
    return "other";
  }

  function nomeDoDispositivo(ua, so) {
    const navegador = /edg\//i.test(ua || "") ? "Edge" : "Chrome";
    const nomeSo = { macos: "Mac", windows: "Windows", linux: "Linux", chromeos: "ChromeOS", other: "computador" }[so] || "computador";
    return (navegador + " no " + nomeSo).slice(0, 80);
  }

  // Monta o hello. Com `codigo` pareia; com `token` reconecta. Nunca os dois.
  function montarHello(opc) {
    const auth = opc.token
      ? { method: "token", token: opc.token }
      : { method: "pairing_code", code: opc.codigo };
    return envelope("hello", {
      auth,
      device: {
        name: opc.nome || "Chrome",
        os: opc.so || "other",
        app_version: String(opc.versao || "0").slice(0, 32),
        locale: /^pt/i.test(opc.idioma || "") ? "pt-BR" : "en",
      },
      paused: false,
      kind: "browser",
      capabilities: CAPACIDADES.slice(),
    }, null, opc.aleatorio);
  }

  // Interpreta um quadro recebido. Devolve {ok:true, msg} ou {ok:false}. Descarta o que fugir do envelope.
  function lerQuadro(texto) {
    if (typeof texto !== "string" || texto.length > MAX_QUADRO_BYTES) return { ok: false };
    let m;
    try {
      m = JSON.parse(texto);
    } catch (e) {
      return { ok: false };
    }
    if (!m || typeof m !== "object" || m.v !== VERSAO_PROTOCOLO) return { ok: false };
    if (typeof m.id !== "string" || !/^[A-Za-z0-9_-]{8,64}$/.test(m.id)) return { ok: false };
    if (typeof m.type !== "string" || !m.payload || typeof m.payload !== "object") return { ok: false };
    return { ok: true, msg: m };
  }

  // Valida um `request` do servidor. Só aceita ferramentas browser_*: qualquer outra é unsupported_tool.
  function lerRequest(payload) {
    if (!payload || typeof payload.tool !== "string") return { ok: false, codigo: "invalid_params", mensagem: "request sem tool" };
    if (!Object.prototype.hasOwnProperty.call(OP_DA_FERRAMENTA, payload.tool)) {
      return { ok: false, codigo: "unsupported_tool", mensagem: "esta extensão só executa ferramentas do navegador" };
    }
    const params = payload.params;
    if (params === undefined || params === null || typeof params !== "object" || Array.isArray(params)) {
      return { ok: false, codigo: "invalid_params", mensagem: "params deve ser um objeto" };
    }
    return { ok: true, ferramenta: payload.tool, op: OP_DA_FERRAMENTA[payload.tool], params };
  }

  function respostaOk(idReq, ferramenta, resultado) {
    return envelope("response", { ok: true, tool: ferramenta, result: resultado }, idReq);
  }

  function respostaErro(idReq, codigo, mensagem) {
    return envelope("response", { ok: false, error: { code: codigo, message: String(mensagem || "").slice(0, 300) } }, idReq);
  }

  // Alvo para o log do painel: aba, elemento e host. NUNCA o texto digitado nem a URL completa.
  function alvoDoLog(params, hostDe) {
    const partes = [];
    if (params && Number.isInteger(params.tab_id)) partes.push("tab:" + params.tab_id);
    if (params && typeof params.ref === "string") partes.push("ref:" + params.ref);
    if (params && typeof params.url === "string" && hostDe) partes.push(hostDe(params.url));
    return partes.join(" ").slice(0, 512);
  }

  // ---------- reconexão ----------

  // 1 s, 2 s, 4 s ... até 60 s, com variação aleatória (de metade ao total da espera).
  function proximaEspera(tentativa, aleatorio) {
    const r = typeof aleatorio === "number" ? aleatorio : Math.random();
    const n = Math.max(0, Math.floor(tentativa));
    const base = Math.min(ESPERA_MAX_MS, ESPERA_MIN_MS * Math.pow(2, Math.min(n, 10)));
    return Math.round(base / 2 + r * (base / 2));
  }

  // Máquina de estados da conexão direta.
  // Estados: desligado | conectando | conectado | offline | recusado | revogado | substituido | erro
  //  - desligado: modo direto sem pareamento ativo (ou o usuário desconectou);
  //  - offline: caiu e vai tentar de novo (espera exponencial);
  //  - recusado: código de pareamento inválido ou expirado (precisa de código novo, sem tentar de novo);
  //  - revogado: token inválido ou revogado no painel (apaga o token, precisa parear de novo);
  //  - substituido: outra conexão do mesmo dispositivo tomou o lugar (não reconecta, evita briga);
  //  - erro: versão do protocolo não suportada (não adianta insistir).
  function criarMaquina() {
    const m = {
      estado: "desligado",
      tentativa: 0,
      motivo: "",
      ligar() {
        m.estado = "conectando";
        m.motivo = "";
        return m.estado;
      },
      desligar() {
        m.estado = "desligado";
        m.tentativa = 0;
        m.motivo = "";
        return m.estado;
      },
      aoWelcome() {
        m.estado = "conectado";
        m.tentativa = 0;
        m.motivo = "";
        return m.estado;
      },
      // info: {codigo (de fechamento WS), erro (code do quadro `error`), usandoCodigo, retryAposS}
      aoFechar(info, aleatorio) {
        const i = info || {};
        const decisao = { reconectar: false, esperaMs: 0, apagarToken: false, apagarCodigo: false };
        const fim = (estado, motivo) => {
          m.estado = estado;
          m.motivo = motivo || "";
          return Object.assign(decisao, { estado });
        };
        if (m.estado === "desligado") return Object.assign(decisao, { estado: "desligado" });
        if (i.codigo === 4001 || i.erro === "token_revoked") {
          decisao.apagarToken = true;
          return fim("revogado", "token_revoked");
        }
        if (i.erro === "token_invalid") {
          decisao.apagarToken = true;
          return fim("revogado", "token_invalid");
        }
        if (i.erro === "pairing_invalid" || i.erro === "pairing_expired") {
          decisao.apagarCodigo = true;
          return fim("recusado", i.erro);
        }
        if (i.codigo === 4401) {
          // Autenticação recusada sem detalhe: com código é código ruim; com token é token ruim.
          if (i.usandoCodigo) {
            decisao.apagarCodigo = true;
            return fim("recusado", "pairing_invalid");
          }
          decisao.apagarToken = true;
          return fim("revogado", "token_invalid");
        }
        if (i.codigo === 4409 || i.erro === "unsupported_version") return fim("erro", "unsupported_version");
        if (i.codigo === 4009 || i.erro === "replaced") return fim("substituido", "replaced");
        // Demais casos (rede, 4408, 4429, 1006...): tenta de novo com espera crescente.
        m.tentativa += 1;
        let espera = proximaEspera(m.tentativa - 1, aleatorio);
        if (i.codigo === 4429 || i.erro === "rate_limited") {
          const pedido = Math.max(0, Number(i.retryAposS) || 0) * 1000;
          espera = Math.max(espera, Math.min(pedido, 15 * 60 * 1000));
        }
        // Falha durante o pareamento (sem welcome) não gasta o código: o servidor o consome só no sucesso.
        decisao.reconectar = true;
        decisao.esperaMs = espera;
        return fim("offline", i.erro || "");
      },
    };
    return m;
  }

  // ---------- fila de confirmações (ações sensíveis, no modo direto) ----------
  // Cada pendência: uso único, presa à aba e ao elemento, com validade de 120 s.
  // `adicionar` devolve {id, promessa}; a promessa resolve com um destes valores:
  //   "aprovado" | "negado" | "expirou" | "revogada" (aba saiu do grupo) | "cancelada" (o servidor desistiu) | "cheia"
  function criarFilaConfirmacoes(opc) {
    const o = opc || {};
    const agora = o.agora || Date.now;
    const validade = o.validadeMs || VALIDADE_CONFIRMACAO_MS;
    const maximo = o.maximo || MAX_CONFIRMACOES;
    const itens = new Map();

    function encerrar(id, resultado) {
      const it = itens.get(id);
      if (!it) return false;
      itens.delete(id);
      it.resolver(resultado);
      return true;
    }
    function varrer() {
      const t = agora();
      for (const [id, it] of [...itens]) if (it.expira <= t) encerrar(id, "expirou");
    }
    return {
      adicionar(dados) {
        varrer();
        const id = dados.id;
        if (itens.size >= maximo || itens.has(id)) return { id, promessa: Promise.resolve("cheia") };
        let resolver;
        const promessa = new Promise((r) => (resolver = r));
        itens.set(id, {
          id,
          tabId: dados.tabId,
          ref: dados.ref || null,
          texto: dados.texto || null,
          descricao: String(dados.descricao || "").slice(0, 300),
          host: String(dados.host || "").slice(0, 200),
          criada: agora(),
          expira: agora() + validade,
          resolver,
        });
        return { id, promessa };
      },
      // O usuário respondeu. Uso único: a segunda resposta (ou uma após expirar) devolve false.
      responder(id, aprovar) {
        varrer();
        return encerrar(id, aprovar === true ? "aprovado" : "negado");
      },
      cancelar(id) {
        return encerrar(id, "cancelada");
      },
      descartarDaAba(tabId) {
        for (const [id, it] of [...itens]) if (it.tabId === tabId) encerrar(id, "revogada");
      },
      descartarTodas() {
        for (const id of [...itens.keys()]) encerrar(id, "cancelada");
      },
      varrer,
      // O que a página de confirmação pode mostrar (nunca o texto que será digitado).
      listar() {
        varrer();
        const t = agora();
        return [...itens.values()].map((it) => ({
          id: it.id,
          descricao: it.descricao,
          host: it.host,
          restanteS: Math.max(0, Math.ceil((it.expira - t) / 1000)),
        }));
      },
      tamanho() {
        varrer();
        return itens.size;
      },
    };
  }

  // Tradução do desfecho da confirmação para o erro devolvido ao servidor.
  function erroDoDesfecho(desfecho) {
    switch (desfecho) {
      case "negado": return { codigo: "user_declined", mensagem: "o usuário recusou a ação" };
      case "expirou": return { codigo: "user_declined", mensagem: "a confirmação expirou (120 s sem resposta)" };
      case "revogada": return { codigo: "permission_denied", mensagem: "acesso à aba revogado" };
      case "cancelada": return { codigo: "cancelled", mensagem: "cancelado" };
      case "cheia": return { codigo: "user_declined", mensagem: "há confirmações demais pendentes" };
      default: return { codigo: "internal", mensagem: "falha na confirmação" };
    }
  }

  const api = {
    VERSAO_PROTOCOLO, SUBPROTOCOLO, CAMINHO, SERVIDOR_PADRAO, CAPACIDADES, OP_DA_FERRAMENTA,
    VALIDADE_CONFIRMACAO_MS, MAX_CONFIRMACOES, MAX_QUADRO_BYTES,
    urlDoServidor, normalizarCodigo, tokenValido, novoId, envelope, sistemaOperacional, nomeDoDispositivo,
    montarHello, lerQuadro, lerRequest, respostaOk, respostaErro, alvoDoLog, proximaEspera, criarMaquina,
    criarFilaConfirmacoes, erroDoDesfecho,
  };
  if (typeof module !== "undefined" && module.exports) module.exports = api;
  raiz.CortexDirect = api;
})(typeof self !== "undefined" ? self : globalThis);
