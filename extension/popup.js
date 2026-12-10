// Popup: cola o código uma vez e libera ou tira a aba atual do grupo CORTEX.
(function () {
  "use strict";
  const $ = (id) => document.getElementById(id);
  const TEXTO_ESTADO = {
    sem_codigo: "Falta colar o código do app.",
    conectando: "Conectando ao app...",
    conectado: "Conectado ao Cortex Desktop.",
    recusado: "O app recusou o código. Gere um novo no app e cole aqui.",
    offline: "App não encontrado. Abra o Cortex Desktop (nova tentativa em instantes).",
  };
  const TEXTO_DIRETO = {
    desligado: "Modo direto: falta parear com o servidor.",
    conectando: "Conectando ao servidor...",
    conectado: "Conectado direto ao servidor do Cortex.",
    offline: "Sem conexão com o servidor. Nova tentativa em instantes.",
    recusado: "Código recusado ou expirado. Gere um novo no painel do Cortex.",
    revogado: "Este navegador foi desconectado no painel. Gere um código novo para parear de novo.",
    substituido: "Outra conexão deste navegador assumiu o lugar desta.",
    erro: "Versão do protocolo incompatível. Atualize a extensão.",
  };
  let abaAtual = null;
  let modoAtual = "local";

  // Aberto como janela de ajustes (do painel lateral), "esta aba" é a ativa da última janela normal em foco.
  async function abaDeTrabalho() {
    if (new URLSearchParams(location.search).get("janela") === "1") {
      const j = await chrome.windows.getLastFocused({ windowTypes: ["normal"] });
      const [a] = await chrome.tabs.query({ active: true, windowId: j.id });
      return a || null;
    }
    const [aba] = await chrome.tabs.query({ active: true, currentWindow: true });
    return aba || null;
  }

  function falar(texto) {
    $("msg").textContent = texto || "";
  }

  function enviar(cmd, extra) {
    return chrome.runtime.sendMessage(Object.assign({ __popup: true, cmd }, extra)).then((r) => {
      if (r && r.erro) throw new Error(r.erro);
      return r;
    });
  }

  async function atualizar() {
    abaAtual = await abaDeTrabalho();
    const e = await enviar("estado");
    modoAtual = e.modo;
    for (const r of document.querySelectorAll('input[name="modo"]')) r.checked = r.value === e.modo;
    const direto = e.modo === "direto";
    const caixa = $("estado");
    const ok = direto ? e.direto.estado === "conectado" : e.motivo === "conectado";
    caixa.textContent = direto ? TEXTO_DIRETO[e.direto.estado] || e.direto.estado : TEXTO_ESTADO[e.motivo] || e.motivo;
    caixa.className = "estado" + (ok ? " ok" : "");
    if (ok) caixa.textContent += " Abas no grupo CORTEX: " + e.grupo + ".";
    $("abrir-chat").classList.toggle("oculto", !(ok && direto));
    $("bloco-direto").classList.toggle("oculto", !direto);
    $("bloco-codigo").classList.toggle("oculto", direto || (e.tem_codigo && e.motivo === "conectado"));
    $("porta").value = e.porta;
    if (direto) {
      if (!$("servidor").value) $("servidor").value = e.direto.servidor || e.direto.padrao;
      $("desconectar").classList.toggle("oculto", !e.direto.pareado);
      if (e.direto.confirmacoes > 0) falar("Há " + e.direto.confirmacoes + " ação(ões) aguardando sua confirmação.");
    }
    if (abaAtual) {
      const v = await enviar("verificar", { tabId: abaAtual.id });
      $("liberar").classList.toggle("oculto", v.no_grupo);
      $("tirar").classList.toggle("oculto", !v.no_grupo);
    }
  }

  async function liberar() {
    await enviar("liberar", { tabId: abaAtual.id });
    falar("Aba liberada. Ela agora está no grupo CORTEX.");
    $("aviso").classList.add("oculto");
    await atualizar();
  }

  for (const r of document.querySelectorAll('input[name="modo"]')) {
    r.addEventListener("change", async () => {
      try {
        await enviar("modo", { modo: r.value });
        setTimeout(() => atualizar().catch((e) => falar(e.message)), 400);
      } catch (e) {
        falar(e.message);
      }
    });
  }

  // O pedido de permissão precisa nascer do clique do usuário, por isso é feito aqui e não no service worker.
  async function garantirPermissao(padrao) {
    if (await chrome.permissions.contains({ origins: [padrao] })) return true;
    return chrome.permissions.request({ origins: [padrao] });
  }

  // sidePanel.open só vale dentro do gesto do usuário (este clique).
  $("abrir-chat").addEventListener("click", async () => {
    try {
      await chrome.sidePanel.open({ windowId: abaAtual.windowId });
      window.close();
    } catch (e) {
      falar("Não foi possível abrir o painel: " + e.message);
    }
  });

  $("parear").addEventListener("click", async () => {
    try {
      const alvo = CortexDirect.urlDoServidor($("servidor").value);
      if (!alvo.ok) return falar(alvo.erro);
      if (!CortexDirect.normalizarCodigo($("codigo-direto").value)) return falar("Código inválido. Use o formato XXXX-XXXX.");
      if (!(await garantirPermissao(alvo.padraoPermissao))) return falar("Sem permissão para falar com " + alvo.host + ". Pareamento cancelado.");
      await enviar("parear", { servidor: $("servidor").value, codigo: $("codigo-direto").value });
      $("codigo-direto").value = "";
      falar("Pareando...");
      setTimeout(() => atualizar().catch((e) => falar(e.message)), 1500);
    } catch (e) {
      falar(e.message);
    }
  });

  $("desconectar").addEventListener("click", async () => {
    try {
      await enviar("desconectar");
      falar("Desconectado. Para remover o dispositivo da lista, revogue no painel do Cortex.");
      await atualizar();
    } catch (e) {
      falar(e.message);
    }
  });

  $("salvar").addEventListener("click", async () => {
    try {
      await enviar("salvar", { token: $("codigo").value, porta: parseInt($("porta").value, 10) });
      $("codigo").value = "";
      falar("Código salvo.");
      setTimeout(atualizar, 800);
    } catch (e) {
      falar(e.message);
    }
  });

  $("liberar").addEventListener("click", async () => {
    try {
      const v = await enviar("verificar", { tabId: abaAtual.id });
      if (v.risco) {
        const tipo = v.risco === "email" ? "de e-mail" : "de banco ou pagamento";
        $("aviso-titulo").textContent = "Esta aba parece ser " + tipo + " (" + v.host + ").";
        $("aviso").classList.remove("oculto");
        return;
      }
      await liberar();
    } catch (e) {
      falar(e.message);
    }
  });
  $("aviso-sim").addEventListener("click", () => liberar().catch((e) => falar(e.message)));
  $("aviso-nao").addEventListener("click", () => $("aviso").classList.add("oculto"));
  $("tirar").addEventListener("click", async () => {
    try {
      await enviar("tirar", { tabId: abaAtual.id });
      falar("Aba removida do grupo. O Cortex não enxerga mais esta aba.");
      await atualizar();
    } catch (e) {
      falar(e.message);
    }
  });

  atualizar().catch((e) => falar(e.message));
})();
