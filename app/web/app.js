/* Liga a tela aos comandos do Rust. Nenhuma regra de seguranca aqui: a tela
   so mostra o retrato que o Rust devolve e manda pedidos de forma valida. */

let idioma = "pt-BR";
/* Ultimo retrato recebido do Rust. Os botoes leem o booleano daqui (nunca o
   texto visivel), para funcionar igual nos dois idiomas. */
let ultimoEstado = { paused: false };
let cancelarEscutas = [];

function $(id) {
  return document.getElementById(id);
}

function mostrar(id, visivel) {
  $(id).classList.toggle("oculto", !visivel);
}

function aviso(mensagem) {
  $("aviso-conexao").textContent = mensagem || "";
}

function erro(motivo) {
  const chave =
    {
      length: "err_code_length",
      char: "err_code_char",
      url: "err_url",
      app: "err_app_name",
      pair: "err_pair",
    }[motivo] || "err_generic";
  aviso(texto(idioma, chave));
}

/** Pinta a tela com o retrato devolvido pelo Rust. */
function pintar(snap) {
  if (!snap) {
    return;
  }
  ultimoEstado = { paused: snap.paused === true };
  idioma = snap.language || idioma;
  aplicarIdioma(idioma);
  $("idioma").textContent = idioma;

  const status = snap.status || { kind: "idle" };
  const pilula = $("pilula-status");
  pilula.textContent = rotuloStatus(idioma, status);
  pilula.className = "pilula";
  if (status.kind === "connected") {
    pilula.classList.add("ok");
  }
  if (snap.paused) {
    pilula.classList.add("pausado");
  }

  // Conexao: login (endereco), pareamento (codigo) ou pareado.
  const pareado = ["connected", "replaced"].includes(status.kind);
  const precisaParear = status.kind === "needs_pairing";
  mostrar("bloco-login", !pareado);
  mostrar("bloco-pareamento", !pareado && precisaParear);
  mostrar("bloco-pareado", pareado);
  if (pareado) {
    const alvo = String(snap.server_url || "").replace(/^wss:\/\//, "");
    $("texto-pareado").textContent = texto(idioma, "paired_as") + " " + alvo;
  } else if (!snap.server_url) {
    $("texto-pareado").textContent = texto(idioma, "not_paired");
  }
  if (document.activeElement !== $("servidor")) {
    $("servidor").value = snap.server_url || "";
  }

  // Pausa: rotulo e acao derivados do booleano do Rust.
  const pausa = alvoPausa(ultimoEstado.paused);
  $("texto-pausa").textContent = ultimoEstado.paused
    ? texto(idioma, "paused")
    : texto(idioma, "active");
  $("alternar-pausa").textContent = texto(idioma, pausa.rotulo);
  $("alternar-pausa").className = ultimoEstado.paused ? "primaria" : "";

  // Pastas
  const pastas = snap.folders || [];
  const listaPastas = $("lista-pastas");
  listaPastas.textContent = "";
  pastas.forEach((caminho) => {
    const li = document.createElement("li");
    const span = document.createElement("span");
    span.textContent = caminho;
    const botao = document.createElement("button");
    botao.type = "button";
    botao.textContent = texto(idioma, "remove");
    botao.addEventListener("click", () => removerPasta(caminho));
    li.appendChild(span);
    li.appendChild(botao);
    listaPastas.appendChild(li);
  });
  mostrar("vazio-pastas", pastas.length === 0);

  // Apps
  const apps = snap.apps || [];
  const listaApps = $("lista-apps");
  listaApps.textContent = "";
  apps.forEach((nome) => {
    const li = document.createElement("li");
    const span = document.createElement("span");
    span.textContent = nome;
    const botao = document.createElement("button");
    botao.type = "button";
    botao.textContent = texto(idioma, "remove");
    botao.addEventListener("click", () => removerApp(nome));
    li.appendChild(span);
    li.appendChild(botao);
    listaApps.appendChild(li);
  });
  mostrar("vazio-apps", apps.length === 0 && !snap.allow_all_apps);
  $("liberar-todos").checked = !!snap.allow_all_apps;

  pintarNavegador(snap.browser);
  pintarTerminal(snap.terminal);

  // Registro
  $("log").textContent = (snap.log || []).join("\n");
}

/** Estado da extensao do navegador (so mostra; as regras ficam no Rust). */
function pintarNavegador(b) {
  if (!b) {
    return;
  }
  const pilula = $("pilula-extensao");
  pilula.className = "pilula";
  let chave = "ext_waiting";
  if (!b.enabled) {
    chave = "ext_off";
  } else if (b.connected) {
    chave = "ext_connected";
    pilula.classList.add("ok");
  }
  pilula.textContent = texto(idioma, chave);
  let detalhe = "";
  if (b.enabled && b.connected && typeof b.tabs === "number") {
    detalhe = texto(idioma, "ext_connected_tabs") + b.tabs;
  }
  $("texto-extensao").textContent = detalhe;
  $("codigo-extensao").value = b.code || "";
  const falha = $("erro-extensao");
  falha.textContent = b.error ? texto(idioma, "ext_port_error") + b.error : "";
  falha.classList.toggle("oculto", !b.error);
  if (document.activeElement !== $("ponte-porta")) {
    $("ponte-porta").value = b.port;
  }
  $("ponte-ligada").checked = !!b.enabled;
}

/** Estado do terminal (so mostra; quem confirma e valida e o Rust). */
function pintarTerminal(t) {
  if (!t) {
    return;
  }
  const ligado = !!t.enabled;
  $("terminal-ligado").checked = ligado;
  $("terminal-alerta").classList.toggle("oculto", !ligado);
  $("terminal-modos").classList.toggle("oculto", !ligado);
  document.querySelectorAll('input[name="terminal-modo"]').forEach((radio) => {
    radio.checked = radio.value === (t.mode === "run" ? "run" : "ask");
  });
}

async function recarregar() {
  try {
    pintar(await invoke("snapshot"));
    aviso("");
  } catch (e) {
    erro();
  }
}

async function acao(promessa, motivoPadrao) {
  try {
    pintar(await promessa);
    aviso("");
  } catch (e) {
    erro(motivoPadrao);
  }
}

async function removerPasta(caminho) {
  if (!window.confirm(texto(idioma, "confirm_remove_folder"))) {
    return;
  }
  await acao(invoke("remove_folder", { path: caminho }));
}

async function removerApp(nome) {
  if (!window.confirm(texto(idioma, "confirm_remove_app"))) {
    return;
  }
  await acao(invoke("remove_app", { name: nome }));
}

function ligarEventos() {
  $("idioma").addEventListener("click", () => {
    const novo = idioma === "pt-BR" ? "en" : "pt-BR";
    acao(invoke("set_language", { language: novo }));
  });

  $("salvar-servidor").addEventListener("click", () => {
    const url = $("servidor").value.trim();
    if (!url.startsWith("wss://")) {
      erro("url");
      return;
    }
    acao(invoke("set_server_url", { url: url }), "url");
  });

  $("enviar-codigo").addEventListener("click", () => {
    const normalizado = normalizarCodigo($("codigo").value);
    if (!normalizado.ok) {
      erro(normalizado.motivo);
      return;
    }
    acao(invoke("submit_pairing_code", { code: normalizado.code }), "pair");
  });

  $("alternar-pausa").addEventListener("click", () => {
    // A acao vem do booleano do Rust, nao do texto do botao.
    const pausa = alvoPausa(ultimoEstado.paused);
    acao(invoke("set_paused", { paused: pausa.enviar }));
  });

  $("adicionar-pasta").addEventListener("click", async () => {
    try {
      const caminho = await invoke("pick_folder");
      if (caminho) {
        pintar(await invoke("add_folder", { path: caminho }));
      }
    } catch (e) {
      erro();
    }
  });

  $("liberar-todos").addEventListener("change", async (ev) => {
    // O Rust pede a confirmacao e devolve o estado real; a caixa segue o estado.
    await acao(invoke("set_allow_all_apps", { enabled: ev.target.checked }));
  });

  $("abrir-ao-ligar").addEventListener("change", async (ev) => {
    try {
      ev.target.checked = await invoke("set_autostart", { enabled: ev.target.checked });
    } catch (e) {
      erro();
    }
  });
  invoke("get_autostart")
    .then((ligado) => {
      $("abrir-ao-ligar").checked = !!ligado;
    })
    .catch(() => {});

  $("adicionar-app").addEventListener("click", async () => {
    const nome = $("nome-app").value.trim();
    if (!nome) {
      erro("app");
      return;
    }
    await acao(invoke("add_app", { name: nome }), "app");
    $("nome-app").value = "";
  });

  $("esquecer").addEventListener("click", async () => {
    if (!window.confirm(texto(idioma, "confirm_forget"))) {
      return;
    }
    await acao(invoke("forget_device"));
  });

  $("atualizar-log").addEventListener("click", recarregar);

  $("copiar-codigo").addEventListener("click", async () => {
    try {
      await navigator.clipboard.writeText($("codigo-extensao").value);
      $("copiar-codigo").textContent = texto(idioma, "copied");
      setTimeout(() => {
        $("copiar-codigo").textContent = texto(idioma, "copy");
      }, 1500);
    } catch (e) {
      $("codigo-extensao").select();
    }
  });
  $("gerar-codigo").addEventListener("click", async () => {
    if (!window.confirm(texto(idioma, "confirm_regenerate"))) {
      return;
    }
    await acao(invoke("regenerate_ext_code"));
  });
  const salvarPonte = () =>
    acao(
      invoke("set_browser_bridge", {
        enabled: $("ponte-ligada").checked,
        port: parseInt($("ponte-porta").value, 10) || 0,
      }),
    );
  $("ponte-ligada").addEventListener("change", salvarPonte);
  $("salvar-porta").addEventListener("click", salvarPonte);

  // Terminal: o Rust mostra o alerta forte e so muda se o usuario confirmar;
  // se ele negar, o snapshot volta com o estado antigo e a tela se corrige.
  $("terminal-ligado").addEventListener("change", () =>
    acao(invoke("set_terminal_enabled", { enabled: $("terminal-ligado").checked })),
  );
  document.querySelectorAll('input[name="terminal-modo"]').forEach((radio) => {
    radio.addEventListener("change", () => {
      if (radio.checked) {
        acao(invoke("set_terminal_mode", { mode: radio.value }));
      }
    });
  });

  // A bandeja e a conexao avisam quando o estado muda.
  const pararStatus = ouvir("status", recarregar);
  if (pararStatus) {
    cancelarEscutas.push(pararStatus);
  }
  const pararNavegador = ouvir("browser_status", recarregar);
  if (pararNavegador) {
    cancelarEscutas.push(pararNavegador);
  }
  const pararLog = ouvir("abrir-registro", () => {
    $("sec-log").scrollIntoView({ behavior: "smooth" });
    recarregar();
  });
  if (pararLog) {
    cancelarEscutas.push(pararLog);
  }
}

window.addEventListener("DOMContentLoaded", () => {
  ligarEventos();
  recarregar();
  // Estado de conexao muda sem a tela pedir: atualiza de tempos em tempos.
  setInterval(recarregar, 4000);
});

window.addEventListener("beforeunload", () => {
  cancelarEscutas.forEach((parar) => {
    try {
      parar();
    } catch (e) {
      /* janela fechando: nada a fazer */
    }
  });
  cancelarEscutas = [];
});
