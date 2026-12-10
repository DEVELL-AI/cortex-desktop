// Painel lateral: chat com o Cortex sobre a aba atual e o grupo CORTEX.
// O token do dispositivo é lido de chrome.storage.local SÓ para o cabeçalho Authorization e nunca é exibido nem logado.
(function () {
  "use strict";
  const C = self.CortexChat;
  const $ = (id) => document.getElementById(id);
  const CHAVE_HIST = "chatHistorico";
  const CHAVE_SIM = "chatSimulado";
  const LIMITE_MS = 5 * 60 * 1000; // um turno do Cortex não passa disso

  let janelaId = null;
  let ctx = { ativa: null, grupo: [] };
  let estado = null;
  let historico = [];
  let simulado = false;
  let enviando = false;
  let controlador = null;
  let novaConversa = false;
  let timerCtx = null;

  function enviarBg(cmd, extra) {
    return chrome.runtime.sendMessage(Object.assign({ __popup: true, cmd }, extra)).then((r) => {
      if (r && r.erro) throw new Error(r.erro);
      return r;
    });
  }

  function desenhar(papel, texto) {
    const d = document.createElement("div");
    d.className = "msg " + papel;
    d.textContent = texto; // textContent: nunca HTML vindo do servidor ou da página
    $("mensagens").appendChild(d);
    $("mensagens").scrollTop = $("mensagens").scrollHeight;
    return d;
  }

  async function guardar(papel, texto) {
    historico = C.acrescentarHistorico(historico, papel, texto);
    await chrome.storage.local.set({ [CHAVE_HIST]: historico });
  }

  function mostrar(id, sim) {
    $(id).classList.toggle("oculto", !sim);
  }

  function pintarContexto() {
    const a = ctx.ativa;
    const linha = $("aba-linha");
    linha.textContent = "";
    if (!a) {
      linha.textContent = "Nenhuma aba ativa.";
    } else {
      const host = C.hostDe(a.url) || "página interna";
      const nome = document.createElement("strong");
      nome.textContent = (a.title || host).slice(0, 80);
      const tag = document.createElement("span");
      tag.className = a.no_grupo ? "dentro" : "fora";
      tag.textContent = a.no_grupo ? " (no grupo CORTEX)" : " (fora do grupo: o Cortex não enxerga)";
      linha.append("Aba atual: ", nome, " - " + host, tag);
    }
    const n = ctx.grupo.length;
    $("grupo-linha").textContent = n
      ? "Grupo CORTEX: " + n + " aba(s): " + ctx.grupo.slice(0, 4).map((t) => C.hostDe(t.url) || "?").join(", ") + (n > 4 ? "..." : "")
      : "Grupo CORTEX vazio. Libere uma aba para o Cortex poder agir.";
    mostrar("liberar", !!a && !a.no_grupo && !!C.hostDe(a.url));
    mostrar("tirar", !!a && a.no_grupo);
  }

  async function atualizarContexto() {
    try {
      estado = await enviarBg("estado");
      const r = await enviarBg("contexto", { windowId: janelaId });
      ctx = { ativa: r.ativa, grupo: r.grupo };
    } catch (e) {
      /* service worker acordando: tenta no próximo evento */
    }
    pintarContexto();
    pintarEstado();
  }

  function agendarContexto() {
    clearTimeout(timerCtx);
    timerCtx = setTimeout(atualizarContexto, 250);
  }

  function conectado() {
    return !!estado && estado.modo === "direto" && estado.direto && estado.direto.estado === "conectado";
  }

  function pintarEstado() {
    const chip = $("estado");
    let ok = conectado();
    let txt = "Desconectado";
    if (simulado) {
      txt = "Simulação";
      ok = false;
    } else if (ok) txt = "Conectado";
    else if (estado && estado.modo === "direto" && estado.direto.estado === "conectando") txt = "Conectando...";
    chip.textContent = txt;
    chip.className = "chip" + (ok ? " ok" : "");

    let msg = "";
    if (!simulado && !ok) {
      if (!estado) msg = "Carregando...";
      else if (estado.modo !== "direto") msg = "O chat usa a conexão direta com o servidor. Nos ajustes, escolha \"Conectar direto ao servidor\" e pareie com o código do painel do Cortex.";
      else if (!estado.direto.pareado) msg = "Este navegador ainda não está pareado. Gere um código em Computador local, no painel do Cortex, e pareie nos ajustes.";
      else msg = "Sem conexão com o servidor do Cortex. A extensão tenta de novo sozinha; confira a internet ou os ajustes.";
    }
    $("desc-texto").textContent = msg;
    mostrar("desconectado", !!msg);
    mostrar("faixa-simulacao", simulado);
    $("enviar").disabled = enviando || (!simulado && !ok);
    $("texto").disabled = !simulado && !ok;
  }

  function resumoRodape() {
    $("rodape").textContent = simulado ? "Simulação" : "";
  }

  async function dadosDeConexao() {
    const l = await chrome.storage.local.get(["servidor", "tokenDireto"]);
    return { url: C.urlDoChat(l.servidor), token: l.tokenDireto || "" };
  }

  async function* eventosDoServidor(pedido, sinal) {
    const { url, token } = await dadosDeConexao();
    if (!url || !token) throw Object.assign(new Error("sem pareamento"), { info: C.erroHttp(401) });
    const r = await fetch(url, {
      method: "POST",
      headers: { "Content-Type": "application/json", Accept: "text/event-stream", Authorization: "Bearer " + token },
      body: JSON.stringify(pedido),
      credentials: "omit",
      cache: "no-store",
      signal: sinal,
    });
    if (!r.ok) {
      let codigo = "";
      try {
        codigo = String((await r.json()).codigo || "");
      } catch (e) {
        /* corpo não era JSON */
      }
      throw Object.assign(new Error("http " + r.status), { info: C.erroHttp(r.status, codigo) });
    }
    const fila = [];
    const parser = C.criarParserSSE((e) => fila.push(e));
    const leitor = r.body.getReader();
    const dec = new TextDecoder();
    for (;;) {
      const { done, value } = await leitor.read();
      if (done) break;
      parser.alimentar(dec.decode(value, { stream: true }));
      while (fila.length) yield fila.shift();
    }
    parser.fechar();
    while (fila.length) yield fila.shift();
  }

  async function* eventosSimulados(pedido, sinal) {
    for (const e of C.simularEventos(pedido.mensagem, pedido.contexto)) {
      if (sinal.aborted) return;
      await new Promise((res) => setTimeout(res, 350));
      yield e;
    }
  }

  async function enviar() {
    if (enviando) return;
    const v = C.validarTexto($("texto").value);
    if (!v.ok) return ($("rodape").textContent = v.erro);
    if (!simulado && !conectado()) return;
    $("texto").value = "";
    enviando = true;
    mostrar("parar", true);
    pintarEstado();
    desenhar("eu", v.texto);
    await guardar("eu", v.texto);
    await atualizarContexto(); // contexto fresco no momento do envio
    const pedido = C.montarPedido(v.texto, C.montarContexto(ctx.ativa, ctx.grupo), novaConversa);
    novaConversa = false;
    controlador = new AbortController();
    const limite = setTimeout(() => controlador.abort(), LIMITE_MS);
    let balao = null;
    let acumulado = "";
    try {
      const fonte = simulado ? eventosSimulados : eventosDoServidor;
      for await (const e of fonte(pedido, controlador.signal)) {
        if (e.evento === "delta" && typeof e.dados.texto === "string") {
          if (!balao) balao = desenhar("cortex", "");
          acumulado += e.dados.texto;
          balao.textContent = acumulado;
          $("mensagens").scrollTop = $("mensagens").scrollHeight;
        } else if (e.evento === "ferramenta") {
          desenhar("ferramenta", "Usando: " + String(e.dados.nome || "ferramenta").slice(0, 40));
        } else if (e.evento === "erro") {
          desenhar("sistema", String(e.dados.mensagem || "O Cortex não conseguiu responder.").slice(0, 300));
        }
      }
      if (acumulado) await guardar("cortex", acumulado);
    } catch (e) {
      if (acumulado) await guardar("cortex", acumulado);
      if (e && e.name === "AbortError") desenhar("sistema", "Interrompido.");
      else if (e && e.info) {
        desenhar("sistema", e.info.texto);
        if (e.info.indisponivel) mostrar("indisponivel", true);
      } else desenhar("sistema", "Falha de rede ao falar com o Cortex.");
    } finally {
      clearTimeout(limite);
      controlador = null;
      enviando = false;
      mostrar("parar", false);
      pintarEstado();
    }
  }

  async function abrirAjustes() {
    await chrome.windows.create({ url: chrome.runtime.getURL("popup.html?janela=1"), type: "popup", width: 380, height: 640 });
  }

  async function definirSimulacao(v) {
    simulado = v;
    await chrome.storage.local.set({ [CHAVE_SIM]: v });
    mostrar("indisponivel", false);
    resumoRodape();
    pintarEstado();
  }

  async function iniciar() {
    const j = await chrome.windows.getCurrent();
    janelaId = j.id;
    const l = await chrome.storage.local.get([CHAVE_HIST, CHAVE_SIM]);
    historico = Array.isArray(l[CHAVE_HIST]) ? l[CHAVE_HIST] : [];
    simulado = l[CHAVE_SIM] === true;
    for (const m of historico) desenhar(m.papel, m.texto);
    resumoRodape();
    await atualizarContexto();
    // Abrir o painel numa aba é o gesto do Master: libera a aba ativa sozinha, exceto e-mail/banco (esses pedem o botão).
    try {
      const a = ctx.ativa;
      if (a && !a.no_grupo && C.hostDe(a.url)) {
        const v = await enviarBg("verificar", { tabId: a.id });
        if (!v.risco) {
          await enviarBg("liberar", { tabId: a.id });
          await atualizarContexto();
        }
      }
    } catch (e) {
      /* fica o botão manual */
    }
    chrome.tabs.onActivated.addListener(agendarContexto);
    chrome.tabs.onUpdated.addListener((id, info) => {
      if (info.status || info.title || info.groupId !== undefined) agendarContexto();
    });
    chrome.tabs.onRemoved.addListener(agendarContexto);
    chrome.tabGroups.onUpdated.addListener(agendarContexto);
    chrome.tabGroups.onRemoved.addListener(agendarContexto);
    setInterval(atualizarContexto, 4000);
  }

  $("enviar").addEventListener("click", enviar);
  $("texto").addEventListener("keydown", (e) => {
    if (e.key === "Enter" && !e.shiftKey) {
      e.preventDefault();
      enviar();
    }
  });
  $("parar").addEventListener("click", () => controlador && controlador.abort());
  $("ajustes").addEventListener("click", () => abrirAjustes().catch(() => {}));
  $("desc-ajustes").addEventListener("click", () => abrirAjustes().catch(() => {}));
  $("usar-simulacao").addEventListener("click", () => definirSimulacao(true));
  $("sair-simulacao").addEventListener("click", () => definirSimulacao(false));
  $("nova").addEventListener("click", async () => {
    if (enviando) return;
    $("mensagens").textContent = "";
    historico = [];
    novaConversa = true;
    await chrome.storage.local.set({ [CHAVE_HIST]: [] });
  });
  $("limpar").addEventListener("click", async () => {
    if (enviando) return;
    $("mensagens").textContent = "";
    historico = [];
    await chrome.storage.local.set({ [CHAVE_HIST]: [] });
    $("rodape").textContent = "Histórico apagado.";
  });
  $("liberar").addEventListener("click", async () => {
    try {
      const v = await enviarBg("verificar", { tabId: ctx.ativa.id });
      if (v.risco && !confirm("Esta aba parece ser de " + (v.risco === "email" ? "e-mail" : "banco ou pagamento") + " (" + v.host + "). O Cortex poderá ler e agir nela. Liberar mesmo assim?")) return;
      await enviarBg("liberar", { tabId: ctx.ativa.id });
      await atualizarContexto();
    } catch (e) {
      $("rodape").textContent = e.message;
    }
  });
  $("tirar").addEventListener("click", async () => {
    try {
      await enviarBg("tirar", { tabId: ctx.ativa.id });
      await atualizarContexto();
    } catch (e) {
      $("rodape").textContent = e.message;
    }
  });

  iniciar().catch((e) => ($("rodape").textContent = String(e && e.message)));
})();
