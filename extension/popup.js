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
  let abaAtual = null;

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
    const [aba] = await chrome.tabs.query({ active: true, currentWindow: true });
    abaAtual = aba || null;
    const e = await enviar("estado");
    const caixa = $("estado");
    caixa.textContent = TEXTO_ESTADO[e.motivo] || e.motivo;
    caixa.className = "estado" + (e.motivo === "conectado" ? " ok" : "");
    if (e.motivo === "conectado") caixa.textContent += " Abas no grupo CORTEX: " + e.grupo + ".";
    $("porta").value = e.porta;
    $("bloco-codigo").classList.toggle("oculto", e.tem_codigo && e.motivo === "conectado");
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
