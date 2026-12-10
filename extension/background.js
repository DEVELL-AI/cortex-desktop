// Service worker do Cortex Navegador (MV3).
// Regra central: só abas dentro de um grupo CORTEX criado por esta extensão
// são visíveis ou controláveis. A checagem é refeita a CADA operação.
importScripts("logic.js");

const L = self.CortexLogic;
const VERSAO = chrome.runtime.getManifest().version;
const PORTA_PADRAO = 47891;
const PROTOCOLO = 1;
const PING_MS = 20000;
const ALARME = "cortex-reconectar";
const ESPERA_CARGA_MS = 15000;
const MAX_CAPTURA_B64 = 1200000;
const pendentes = L.criarPendentes();

let ws = null;
let conectado = false; // recebeu welcome
let motivo = "sem_codigo"; // sem_codigo | conectando | conectado | recusado | offline
let tentativa = 0;
let temporizador = null;
let pingTimer = null;
const emAndamento = new Map(); // id do request -> {tabId, abortar}

// ---------- grupos CORTEX ----------

async function gruposCortex() {
  const { grupos } = await chrome.storage.session.get("grupos");
  return new Set(grupos || []);
}
async function salvarGrupos(set) {
  await chrome.storage.session.set({ grupos: [...set] });
}

// Confere os grupos guardados: some o que foi apagado ou renomeado por fora.
async function gruposVivos() {
  const set = await gruposCortex();
  const vivos = new Set();
  for (const id of set) {
    try {
      const g = await chrome.tabGroups.get(id);
      if (g.title === L.NOME_GRUPO) vivos.add(id);
    } catch (e) {
      /* grupo não existe mais */
    }
  }
  if (vivos.size !== set.size) await salvarGrupos(vivos);
  return vivos;
}

async function abasDoGrupo() {
  const vivos = await gruposVivos();
  const saida = [];
  for (const id of vivos) saida.push(...(await chrome.tabs.query({ groupId: id })));
  return saida;
}

class ErroOp extends Error {
  constructor(code, message) {
    super(message);
    this.code = code;
  }
}

async function exigirNoGrupo(tabId) {
  let aba;
  try {
    aba = await chrome.tabs.get(tabId);
  } catch (e) {
    throw new ErroOp("not_found", "aba não encontrada");
  }
  const vivos = await gruposVivos();
  if (aba.groupId === -1 || !vivos.has(aba.groupId)) {
    throw new ErroOp("permission_denied", "esta aba não está no grupo CORTEX");
  }
  return aba;
}

async function liberarAba(tabId) {
  const aba = await chrome.tabs.get(tabId);
  const vivos = await gruposVivos();
  let grupoId = -1;
  if (aba.groupId !== -1 && vivos.has(aba.groupId)) return aba.groupId;
  for (const id of vivos) {
    const g = await chrome.tabGroups.get(id);
    if (g.windowId === aba.windowId) grupoId = id;
  }
  if (grupoId === -1) {
    grupoId = await chrome.tabs.group({ tabIds: [tabId] });
    await chrome.tabGroups.update(grupoId, { title: L.NOME_GRUPO, color: "purple" });
    vivos.add(grupoId);
    await salvarGrupos(vivos);
  } else {
    await chrome.tabs.group({ tabIds: [tabId], groupId: grupoId });
  }
  await avisarGrupo();
  return grupoId;
}

async function tirarDoGrupo(tabId) {
  await chrome.tabs.ungroup(tabId);
  revogar(tabId);
  await avisarGrupo();
}

// ---------- revogação imediata ----------

function revogar(tabId) {
  pendentes.descartarDaAba(tabId);
  for (const item of emAndamento.values()) {
    if (item.tabId === tabId) item.abortar(new ErroOp("permission_denied", "acesso à aba revogado"));
  }
}

chrome.tabs.onRemoved.addListener((tabId) => {
  revogar(tabId);
  avisarGrupo();
});
chrome.tabs.onUpdated.addListener((tabId, info) => {
  if (info.groupId !== undefined) {
    // Entrou ou saiu de algum grupo: se já não é CORTEX, revoga na hora.
    exigirNoGrupo(tabId).catch(() => revogar(tabId));
    avisarGrupo();
  }
});
chrome.tabGroups.onRemoved.addListener(async (g) => {
  const set = await gruposCortex();
  if (set.delete(g.id)) await salvarGrupos(set);
  avisarGrupo();
});
chrome.tabGroups.onUpdated.addListener(async (g) => {
  if (g.title !== L.NOME_GRUPO) {
    const set = await gruposCortex();
    if (set.delete(g.id)) {
      await salvarGrupos(set);
      for (const a of await chrome.tabs.query({ groupId: g.id })) revogar(a.id);
    }
    avisarGrupo();
  }
});

async function avisarGrupo() {
  if (!conectado) return;
  const abas = await abasDoGrupo();
  enviar({ type: "event", name: "group_changed", tabs: abas.length });
}

// ---------- injeção e mensagens ----------

async function noConteudo(tabId, mensagem) {
  try {
    await chrome.scripting.executeScript({ target: { tabId }, files: ["content.js"] });
  } catch (e) {
    throw new ErroOp("permission_denied", "esta página não permite leitura (página interna do navegador ou da loja)");
  }
  let resp;
  try {
    resp = await chrome.tabs.sendMessage(tabId, Object.assign({ __cortex: true }, mensagem));
  } catch (e) {
    throw new ErroOp("internal", "a página não respondeu");
  }
  if (!resp) throw new ErroOp("internal", "sem resposta da página");
  if (resp.erro) throw new ErroOp(resp.erro.code, resp.erro.message);
  return resp.ok;
}

function esperarCarga(tabId) {
  return new Promise((resolve) => {
    let feito = false;
    const fim = () => {
      if (feito) return;
      feito = true;
      chrome.tabs.onUpdated.removeListener(ouvinte);
      clearTimeout(t);
      resolve();
    };
    const ouvinte = (id, info) => {
      if (id === tabId && info.status === "complete") fim();
    };
    chrome.tabs.onUpdated.addListener(ouvinte);
    const t = setTimeout(fim, ESPERA_CARGA_MS);
    chrome.tabs.get(tabId).then((a) => a.status === "complete" && fim()).catch(fim);
  });
}

function resumoAba(a) {
  return { tab_id: a.id, title: a.title || "", url: a.url || a.pendingUrl || "", active: !!a.active, window_id: a.windowId };
}

// ---------- operações ----------

function pedirConfirmacao(op, params, aba, descritor) {
  const host = L.hostDe(aba.url || "");
  const pending_id = pendentes.criar({
    op, params, tab_id: aba.id, ref: params.ref || null, texto: descritor ? descritor.text : null,
  });
  return { sensitive: true, pending_id, description: L.descreverAcao(op, descritor, host) };
}

const OPS = {
  async tabs_list() {
    return { tabs: (await abasDoGrupo()).map(resumoAba) };
  },

  async tab_read(p) {
    await exigirNoGrupo(p.tab_id);
    const r = await noConteudo(p.tab_id, { cmd: "read", max_chars: p.max_chars, include_elements: p.include_elements });
    await exigirNoGrupo(p.tab_id);
    return Object.assign({ tab_id: p.tab_id }, r);
  },

  async tab_click(p, confirmado) {
    const aba = await exigirNoGrupo(p.tab_id);
    const sonda = await noConteudo(p.tab_id, { cmd: "probe", ref: p.ref });
    if (!confirmado && L.cliqueSensivel(sonda.descriptor)) return pedirConfirmacao("tab_click", p, aba, sonda.descriptor);
    await exigirNoGrupo(p.tab_id);
    return Object.assign({ tab_id: p.tab_id }, await noConteudo(p.tab_id, { cmd: "click", ref: p.ref }));
  },

  async tab_type(p, confirmado) {
    const aba = await exigirNoGrupo(p.tab_id);
    const sonda = await noConteudo(p.tab_id, { cmd: "probe", ref: p.ref });
    if (!confirmado && L.digitacaoSensivel(sonda.descriptor, p.submit)) {
      return pedirConfirmacao("tab_type", p, aba, sonda.descriptor);
    }
    await exigirNoGrupo(p.tab_id);
    return Object.assign(
      { tab_id: p.tab_id },
      await noConteudo(p.tab_id, { cmd: "type", ref: p.ref, text: p.text, clear: p.clear, submit: p.submit }),
    );
  },

  async tab_scroll(p) {
    await exigirNoGrupo(p.tab_id);
    return Object.assign(
      { tab_id: p.tab_id },
      await noConteudo(p.tab_id, { cmd: "scroll", ref: p.ref, direction: p.direction, amount: p.amount }),
    );
  },

  async tab_navigate(p, confirmado) {
    const aba = await exigirNoGrupo(p.tab_id);
    if (p.url !== undefined) {
      if (!L.eHttp(p.url)) throw new ErroOp("invalid_params", "só http e https");
      if (!confirmado && L.eDominioFinanceiro(p.url)) return pedirConfirmacao("tab_navigate", p, aba, null);
      await chrome.tabs.update(p.tab_id, { url: p.url });
    } else if (p.action === "back") await chrome.tabs.goBack(p.tab_id);
    else if (p.action === "forward") await chrome.tabs.goForward(p.tab_id);
    else if (p.action === "reload") await chrome.tabs.reload(p.tab_id);
    else throw new ErroOp("invalid_params", "informe url ou action");
    await esperarCarga(p.tab_id);
    return resumoAba(await exigirNoGrupo(p.tab_id));
  },

  async tab_open(p, confirmado) {
    if (!L.eHttp(p.url)) throw new ErroOp("invalid_params", "só http e https");
    const vivos = await gruposVivos();
    if (vivos.size === 0) throw new ErroOp("not_found", "nenhuma aba no grupo CORTEX: clique no ícone da extensão numa aba");
    if (!confirmado && L.eDominioFinanceiro(p.url)) {
      return pedirConfirmacao("tab_open", p, { id: -1, url: p.url }, null);
    }
    const grupoId = [...vivos][0];
    const g = await chrome.tabGroups.get(grupoId);
    const aba = await chrome.tabs.create({ url: p.url, windowId: g.windowId, active: false });
    await chrome.tabs.group({ tabIds: [aba.id], groupId: grupoId });
    await esperarCarga(aba.id);
    await avisarGrupo();
    return resumoAba(await exigirNoGrupo(aba.id));
  },

  async tab_screenshot(p) {
    const aba = await exigirNoGrupo(p.tab_id);
    await chrome.tabs.update(p.tab_id, { active: true });
    await new Promise((r) => setTimeout(r, 200));
    await exigirNoGrupo(p.tab_id);
    const url = await chrome.tabs.captureVisibleTab(aba.windowId, { format: "png" });
    const blob = await (await fetch(url)).blob();
    const img = await createImageBitmap(blob);
    let max = 1280;
    for (let i = 0; i < 4; i++, max = Math.round(max * 0.75)) {
      const t = L.escalaPara(img.width, img.height, max);
      const canvas = new OffscreenCanvas(t.width, t.height);
      canvas.getContext("2d").drawImage(img, 0, 0, t.width, t.height);
      for (const mime of i < 2 ? ["image/png"] : ["image/jpeg"]) {
        const b = await canvas.convertToBlob(mime === "image/jpeg" ? { type: mime, quality: 0.7 } : { type: mime });
        const b64 = await paraBase64(b);
        if (b64.length <= MAX_CAPTURA_B64) return { tab_id: p.tab_id, mime, data_base64: b64, width: t.width, height: t.height };
      }
    }
    throw new ErroOp("too_large", "captura grande demais");
  },

  async tab_close(p) {
    await exigirNoGrupo(p.tab_id);
    await chrome.tabs.remove(p.tab_id);
    revogar(p.tab_id);
    await avisarGrupo();
    return { closed: true, tab_id: p.tab_id };
  },

  // Segundo passo das ações sensíveis: o app já perguntou ao usuário.
  async confirm_action(p) {
    const pend = pendentes.pegar(p.pending_id);
    if (!pend) throw new ErroOp("not_found", "confirmação expirada ou desconhecida");
    if (p.approve !== true) throw new ErroOp("user_declined", "o usuário recusou");
    if (pend.op !== "tab_open") {
      await exigirNoGrupo(pend.tab_id);
      // Revalida o elemento: se a página mudou, não executa às cegas.
      if (pend.ref && (pend.op === "tab_click" || pend.op === "tab_type")) {
        const sonda = await noConteudo(pend.tab_id, { cmd: "probe", ref: pend.ref });
        if (pend.texto !== null && sonda.descriptor.text !== pend.texto) {
          throw new ErroOp("stale_ref", "o elemento mudou depois do pedido de confirmação");
        }
      }
    }
    return OPS[pend.op](pend.params, true);
  },
};

function paraBase64(blob) {
  return blob.arrayBuffer().then((buf) => {
    const bytes = new Uint8Array(buf);
    let bin = "";
    for (let i = 0; i < bytes.length; i += 0x8000) bin += String.fromCharCode.apply(null, bytes.subarray(i, i + 0x8000));
    return btoa(bin);
  });
}

// Valida a forma dos parâmetros (o app valida também; aqui é defesa em profundidade).
function validar(op, p) {
  const tab = (x) => Number.isInteger(x) && x >= 0;
  const ref = (x) => typeof x === "string" && /^[A-Za-z0-9_-]{1,32}$/.test(x);
  if (typeof p !== "object" || p === null) return false;
  switch (op) {
    case "tabs_list": return true;
    case "tab_read": case "tab_screenshot": case "tab_close": return tab(p.tab_id);
    case "tab_click": return tab(p.tab_id) && ref(p.ref);
    case "tab_type": return tab(p.tab_id) && ref(p.ref) && typeof p.text === "string";
    case "tab_scroll": return tab(p.tab_id) && (p.ref === undefined || ref(p.ref));
    case "tab_navigate": return tab(p.tab_id) && (typeof p.url === "string" || typeof p.action === "string");
    case "tab_open": return typeof p.url === "string";
    case "confirm_action": return typeof p.pending_id === "string" && typeof p.approve === "boolean";
    default: return false;
  }
}

async function executar(id, op, params) {
  if (!Object.prototype.hasOwnProperty.call(OPS, op) || !validar(op, params)) {
    throw new ErroOp("invalid_params", "operação ou parâmetros inválidos");
  }
  const tabId = Number.isInteger(params.tab_id) ? params.tab_id : -2;
  let abortar;
  const corte = new Promise((_, rej) => (abortar = rej));
  emAndamento.set(id, { tabId, abortar });
  try {
    return await Promise.race([OPS[op](params, false), corte]);
  } finally {
    emAndamento.delete(id);
  }
}

// ---------- conexão com o app ----------

function enviar(obj) {
  if (ws && ws.readyState === WebSocket.OPEN) ws.send(JSON.stringify(obj));
}

async function config() {
  const { token, porta } = await chrome.storage.local.get(["token", "porta"]);
  return { token: token || "", porta: Number.isInteger(porta) ? porta : PORTA_PADRAO };
}

function mudarEstado(novo) {
  motivo = novo;
  chrome.action.setBadgeText({ text: novo === "conectado" ? "" : "!" });
  chrome.action.setBadgeBackgroundColor({ color: "#b45309" });
}

async function conectar() {
  if (ws && (ws.readyState === WebSocket.OPEN || ws.readyState === WebSocket.CONNECTING)) return;
  const { token, porta } = await config();
  if (!token) return mudarEstado("sem_codigo");
  mudarEstado("conectando");
  let socket;
  try {
    socket = new WebSocket(`ws://127.0.0.1:${porta}/ext`);
  } catch (e) {
    return agendar();
  }
  ws = socket;
  socket.onopen = () => {
    socket.send(JSON.stringify({ type: "hello", version: PROTOCOLO, token, ext_version: VERSAO }));
  };
  socket.onmessage = (ev) => aoReceber(ev.data);
  socket.onclose = (ev) => {
    if (ws !== socket) return;
    ws = null;
    conectado = false;
    clearInterval(pingTimer);
    for (const item of emAndamento.values()) item.abortar(new ErroOp("cancelled", "conexão com o app encerrada"));
    if (ev.code === 4401) return mudarEstado("recusado"); // código errado: espera um código novo
    mudarEstado("offline");
    agendar();
  };
  socket.onerror = () => {};
}

function agendar() {
  clearTimeout(temporizador);
  tentativa += 1;
  const base = Math.min(30000, 1000 * 2 ** Math.min(tentativa, 5));
  temporizador = setTimeout(conectar, base / 2 + Math.random() * (base / 2));
}

function aoReceber(dados) {
  let msg;
  try {
    msg = JSON.parse(dados);
  } catch (e) {
    return;
  }
  if (msg.type === "welcome") {
    conectado = true;
    tentativa = 0;
    mudarEstado("conectado");
    clearInterval(pingTimer);
    pingTimer = setInterval(() => enviar({ type: "ping" }), PING_MS);
    avisarGrupo();
  } else if (msg.type === "req" && typeof msg.id === "string") {
    executar(msg.id, msg.op, msg.params || {})
      .then((result) => enviar({ type: "res", id: msg.id, ok: true, result }))
      .catch((e) => {
        const code = e instanceof ErroOp ? e.code : "internal";
        const message = e instanceof ErroOp ? e.message : "falha inesperada";
        enviar({ type: "res", id: msg.id, ok: false, error: { code, message } });
      });
  } else if (msg.type === "cancel" && emAndamento.has(msg.id)) {
    emAndamento.get(msg.id).abortar(new ErroOp("cancelled", "cancelado pelo app"));
  }
}

// ---------- mensagens do popup ----------

chrome.runtime.onMessage.addListener((msg, sender, responder) => {
  if (sender.id !== chrome.runtime.id || !msg || msg.__popup !== true) return false;
  (async () => {
    switch (msg.cmd) {
      case "estado": {
        const { porta } = await config();
        const { token } = await config();
        return { motivo, porta, tem_codigo: !!token, grupo: (await abasDoGrupo()).length };
      }
      case "salvar": {
        const token = String(msg.token || "").trim();
        if (!/^[A-Za-z0-9_-]{16,128}$/.test(token)) throw new Error("código inválido");
        const porta = Number.isInteger(msg.porta) && msg.porta >= 1024 && msg.porta <= 65535 ? msg.porta : PORTA_PADRAO;
        await chrome.storage.local.set({ token, porta });
        if (ws) ws.close();
        tentativa = 0;
        conectar();
        return { ok: true };
      }
      case "verificar": {
        const aba = await chrome.tabs.get(msg.tabId);
        const vivos = await gruposVivos();
        return { risco: L.tipoDeRisco(aba.url || ""), no_grupo: aba.groupId !== -1 && vivos.has(aba.groupId), host: L.hostDe(aba.url || "") };
      }
      case "liberar":
        await liberarAba(msg.tabId);
        return { ok: true };
      case "tirar":
        await tirarDoGrupo(msg.tabId);
        return { ok: true };
      default:
        throw new Error("comando desconhecido");
    }
  })().then(responder, (e) => responder({ erro: String(e && e.message) }));
  return true;
});

chrome.alarms.create(ALARME, { periodInMinutes: 0.5 });
chrome.alarms.onAlarm.addListener((a) => {
  if (a.name === ALARME) conectar();
});
chrome.runtime.onStartup.addListener(conectar);
chrome.runtime.onInstalled.addListener(conectar);
chrome.storage.onChanged.addListener((mud, area) => {
  if (area === "local" && (mud.token || mud.porta)) conectar();
});
conectar();
