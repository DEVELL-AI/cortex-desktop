// Página de confirmação do modo direto. Monta tudo com textContent (nada de innerHTML).
(function () {
  "use strict";
  const lista = document.getElementById("lista");
  let ultimaChave = null;

  function enviar(cmd, extra) {
    return chrome.runtime.sendMessage(Object.assign({ __popup: true, cmd }, extra));
  }

  function cartao(it) {
    const caixa = document.createElement("div");
    caixa.className = "item";
    const desc = document.createElement("div");
    desc.className = "desc";
    desc.textContent = it.descricao;
    const meta = document.createElement("div");
    meta.className = "peq";
    meta.textContent = (it.host ? "Site: " + it.host + ". " : "") + "Expira em " + it.restanteS + " s.";
    const sim = document.createElement("button");
    sim.className = "sim";
    sim.textContent = "Permitir esta ação";
    const nao = document.createElement("button");
    nao.textContent = "Negar";
    const responder = (aprovar) => {
      sim.disabled = nao.disabled = true;
      enviar("responder", { id: it.id, aprovar }).then(desenhar, desenhar);
    };
    sim.addEventListener("click", () => responder(true));
    nao.addEventListener("click", () => responder(false));
    caixa.append(desc, meta, sim, nao);
    return caixa;
  }

  async function desenhar() {
    let r;
    try {
      r = await enviar("confirmacoes");
    } catch (e) {
      return;
    }
    const itens = (r && r.itens) || [];
    const chave = itens.map((i) => i.id).join("|");
    if (chave === ultimaChave && itens.length > 0) {
      // Mesmas pendências: só atualiza o contador, sem recriar os botões (evita perder o clique).
      itens.forEach((it, n) => {
        const meta = lista.children[n] && lista.children[n].querySelector(".peq");
        if (meta) meta.textContent = (it.host ? "Site: " + it.host + ". " : "") + "Expira em " + it.restanteS + " s.";
      });
      return;
    }
    ultimaChave = chave;
    lista.replaceChildren();
    if (itens.length === 0) {
      const v = document.createElement("p");
      v.className = "vazio";
      v.textContent = "Nenhuma ação aguardando. Você pode fechar esta janela.";
      lista.append(v);
      return;
    }
    for (const it of itens) lista.append(cartao(it));
  }

  desenhar();
  setInterval(desenhar, 2000);
})();
