// Interface do Cortex Desktop. Fala com o Rust por `invoke` e escuta o evento "status".
// Textos em pt-BR e inglês; nada de outro idioma.

const TEXTOS = {
  "pt-BR": {
    pausaTitulo: "Pausa",
    pausaDica: "Com o app pausado, o Cortex não executa nenhuma ação neste computador.",
    pausar: "Pausar agora",
    retomar: "Retomar",
    parearTitulo: "Parear este computador",
    parearDica: "O endereço do servidor começa com wss://. O código de 8 caracteres aparece no dashboard do Cortex.",
    servidor: "Endereço do servidor",
    codigo: "Código de pareamento",
    conectar: "Salvar endereço",
    parear: "Parear",
    desparear: "Desparear",
    pastasTitulo: "Pastas liberadas",
    pastasDica: "O Cortex só lê e grava dentro destas pastas. Tudo fora delas é negado.",
    adicionarPasta: "Adicionar pasta",
    appsTitulo: "Apps liberados",
    appsDica: "Só estes apps podem ser abertos e fechados pelo Cortex.",
    adicionarApp: "Adicionar app",
    nomeDoApp: "Safari, Notas, Excel",
    registroTitulo: "Registro local",
    registroDica: "Cada ação pedida pelo Cortex fica registrada aqui, no computador e no dashboard.",
    remover: "remover",
    nenhumaPasta: "Nenhuma pasta liberada ainda.",
    nenhumApp: "Nenhum app liberado ainda.",
    semRegistro: "Sem registro ainda.",
    precisaServidor: "Salve o endereço do servidor antes de parear.",
    codigoInvalido: "Código inválido: use 8 caracteres, como XXXX-XXXX.",
    precisaApp: "Digite o nome do app.",
    carregando: "Carregando",
    desconhecido: "Estado desconhecido"
  },
  en: {
    pausaTitulo: "Pause",
    pausaDica: "While paused, Cortex runs no actions on this computer.",
    pausar: "Pause now",
    retomar: "Resume",
    parearTitulo: "Pair this computer",
    parearDica: "The server address starts with wss:// . The 8-character code appears on the Cortex dashboard.",
    servidor: "Server address",
    codigo: "Pairing code",
    conectar: "Save address",
    parear: "Pair",
    desparear: "Unpair",
    pastasTitulo: "Allowed folders",
    pastasDica: "Cortex only reads and writes inside these folders. Everything else is denied.",
    adicionarPasta: "Add folder",
    appsTitulo: "Allowed apps",
    appsDica: "Only these apps can be opened and closed by Cortex.",
    adicionarApp: "Add app",
    nomeDoApp: "Safari, Notes, Excel",
    registroTitulo: "Local log",
    registroDica: "Every action Cortex asks for is logged here, on this computer and on the dashboard.",
    remover: "remove",
    nenhumaPasta: "No folder allowed yet.",
    nenhumApp: "No app allowed yet.",
    semRegistro: "No log entries yet.",
    precisaServidor: "Save the server address before pairing.",
    codigoInvalido: "Invalid code: use 8 characters, like XXXX-XXXX.",
    precisaApp: "Type the app name.",
    carregando: "Loading",
    desconhecido: "Unknown state"
  }
};

const invoke = (cmd, args) => window.__TAURI__.core.invoke(cmd, args);
const escutar = (evento, aoReceber) => window.__TAURI__.event.listen(evento, (e) => aoReceber(e.payload));

let estadoAtual = null;
let idioma = "pt-BR";

const el = (id) => document.getElementById(id);
const t = (chave) => (TEXTOS[idioma] && TEXTOS[idioma][chave]) || chave;

function aplicarTextos() {
  document.documentElement.lang = idioma;
  document.querySelectorAll("[data-t]").forEach((no) => {
    const chave = no.dataset.t;
    if (no instanceof HTMLInputElement) {
      no.placeholder = t(chave);
    } else {
      no.textContent = t(chave);
    }
  });
  document.querySelectorAll(".idioma").forEach((b) => {
    b.classList.toggle("ativo", b.dataset.idioma === idioma);
  });
}

function classeDoStatus(status) {
  if (!status) return "";
  if (status.kind === "connected") return "ok";
  if (["connecting", "waiting_retry", "needs_pairing"].includes(status.kind)) return "espera";
  if (["update_required", "replaced", "vault_failed"].includes(status.kind)) return "erro";
  return "";
}

function mensagemDoStatus(status) {
  if (!status) return t("desconhecido");
  const pt = idioma === "pt-BR";
  switch (status.kind) {
    case "idle": return pt ? "Parado" : "Idle";
    case "connecting": return pt ? "Conectando" : "Connecting";
    case "connected": return pt ? "Conectado" : "Connected";
    case "waiting_retry": return pt ? `Tentando de novo em ${status.secs}s` : `Retrying in ${status.secs}s`;
    case "needs_pairing":
      if (status.reason === "code_rejected") return pt ? "Código recusado, tente outro" : "Code rejected, try another";
      if (status.reason === "token_rejected") return pt ? "Pareamento expirado, pareie de novo" : "Pairing expired, pair again";
      return pt ? "Precisa parear" : "Needs pairing";
    case "update_required": return pt ? "Atualize o app" : "Update the app";
    case "replaced": return pt ? "Outra sessão assumiu este computador" : "Another session took over";
    case "vault_failed": return pt ? "Cofre do sistema indisponível" : "System keychain unavailable";
    case "stopped": return pt ? "Encerrado" : "Stopped";
    default: return t("desconhecido");
  }
}

function desenhar(estado) {
  if (!estado) return;
  estadoAtual = estado;
  if (estado.language && estado.language !== idioma) {
    idioma = estado.language;
    aplicarTextos();
  }

  el("ponto-estado").className = "ponto " + classeDoStatus(estado.status);
  el("estado").textContent = mensagemDoStatus(estado.status);

  el("pausa").textContent = estado.paused ? t("retomar") : t("pausar");
  el("pausa").classList.toggle("destaque", !estado.paused);

  if (document.activeElement !== el("servidor")) el("servidor").value = estado.server_url || "";

  const pastas = el("pastas");
  pastas.innerHTML = "";
  if (!estado.folders.length) {
    pastas.innerHTML = `<li class="vazio">${t("nenhumaPasta")}</li>`;
  } else {
    estado.folders.forEach((caminho) => {
      const li = document.createElement("li");
      const nome = document.createElement("span");
      nome.textContent = caminho;
      const botao = document.createElement("button");
      botao.type = "button";
      botao.textContent = t("remover");
      botao.addEventListener("click", async () => desenhar(await invoke("remove_folder", { path: caminho })));
      li.append(nome, botao);
      pastas.append(li);
    });
  }

  const apps = el("apps");
  apps.innerHTML = "";
  if (!estado.apps.length) {
    apps.innerHTML = `<li class="vazio">${t("nenhumApp")}</li>`;
  } else {
    estado.apps.forEach((nomeApp) => {
      const li = document.createElement("li");
      const nome = document.createElement("span");
      nome.textContent = nomeApp;
      const botao = document.createElement("button");
      botao.type = "button";
      botao.textContent = t("remover");
      botao.addEventListener("click", async () => desenhar(await invoke("remove_app", { name: nomeApp })));
      li.append(nome, botao);
      apps.append(li);
    });
  }

  const registro = el("registro");
  const linhas = estado.log && estado.log.length ? estado.log.join("\n") : t("semRegistro");
  const noFim = registro.scrollTop + registro.clientHeight >= registro.scrollHeight - 20;
  registro.textContent = linhas;
  if (noFim) registro.scrollTop = registro.scrollHeight;

  el("dispositivo").textContent = `${estado.device.name} · ${estado.device.os}`;
  el("versao").textContent = `v${estado.device.app_version}`;
}

function avisar(texto, ok = false) {
  const aviso = el("aviso-pareamento");
  aviso.textContent = texto;
  aviso.classList.toggle("ok", ok);
  aviso.hidden = !texto;
}

async function comErro(acao) {
  try {
    const estado = await acao();
    if (estado) desenhar(estado);
    avisar("");
  } catch (erro) {
    avisar(String(erro));
  }
}

function ligarInterface() {
  document.querySelectorAll(".idioma").forEach((botao) => {
    botao.addEventListener("click", () =>
      comErro(async () => {
        idioma = botao.dataset.idioma;
        aplicarTextos();
        return invoke("set_language", { language: idioma });
      })
    );
  });

  el("pausa").addEventListener("click", () =>
    comErro(() => invoke("set_paused", { paused: !(estadoAtual && estadoAtual.paused) }))
  );

  el("conectar").addEventListener("click", () =>
    comErro(async () => {
      const url = el("servidor").value.trim();
      if (!url) {
        avisar(t("precisaServidor"));
        return null;
      }
      return invoke("set_server_url", { url });
    })
  );

  el("parear").addEventListener("click", () =>
    comErro(async () => {
      const codigo = el("codigo").value.trim().toUpperCase();
      if (codigo.replace(/[^0-9A-Z]/g, "").length !== 8) {
        avisar(t("codigoInvalido"));
        return null;
      }
      const estado = await invoke("submit_pairing_code", { code: codigo });
      el("codigo").value = "";
      return estado;
    })
  );

  el("desparear").addEventListener("click", () => comErro(() => invoke("forget_device")));

  el("adicionar-pasta").addEventListener("click", () =>
    comErro(async () => {
      const pasta = await invoke("pick_folder");
      if (!pasta) return null;
      return invoke("add_folder", { path: pasta });
    })
  );

  el("adicionar-app").addEventListener("click", () =>
    comErro(async () => {
      const nome = el("novo-app").value.trim();
      if (!nome) {
        avisar(t("precisaApp"));
        return null;
      }
      const estado = await invoke("add_app", { name: nome });
      el("novo-app").value = "";
      return estado;
    })
  );

  el("novo-app").addEventListener("keydown", (evento) => {
    if (evento.key === "Enter") el("adicionar-app").click();
  });
}

async function iniciar() {
  aplicarTextos();
  ligarInterface();
  await escutar("status", () => comErro(() => invoke("snapshot")));
  await escutar("abrir-registro", () => {
    const cartao = el("registro").closest(".cartao");
    if (cartao) cartao.scrollIntoView({ behavior: "smooth", block: "start" });
  });
  await comErro(() => invoke("snapshot"));
  // O registro e o estado mudam sem a janela pedir: atualiza a cada 2 s enquanto visível.
  setInterval(() => {
    if (document.visibilityState === "visible") comErro(() => invoke("snapshot"));
  }, 2000);
}

window.addEventListener("DOMContentLoaded", iniciar);
