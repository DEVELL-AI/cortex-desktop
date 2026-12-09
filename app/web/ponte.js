/* Ponte da janela com o Rust do app Tauri.
   Com `withGlobalTauri: false` (tauri.conf.json) nao existe window.__TAURI__:
   a unica via e window.__TAURI_INTERNALS__, que o Tauri 2 injeta no webview.
   Nenhuma regra de seguranca aqui: so forma de chamada e texto de erro. */

let invocarCache = null;

function resolverInvocar() {
  if (invocarCache) {
    return invocarCache;
  }
  const internos = window.__TAURI_INTERNALS__;
  if (internos && typeof internos.invoke === "function") {
    invocarCache = (cmd, args) => internos.invoke(cmd, args || {});
    return invocarCache;
  }
  return null;
}

/** Chama um comando do Rust. Rejeita se o webview nao injetou a ponte. */
function invoke(cmd, args) {
  const chamar = resolverInvocar();
  if (!chamar) {
    return Promise.reject(new Error("ponte do app indisponivel"));
  }
  return chamar(cmd, args);
}

/**
 * Escuta um evento emitido pelo Rust (status da conexao, abrir registro).
 * Devolve uma funcao para cancelar a escuta, ou null sem ponte.
 */
function ouvir(nome, aoReceber) {
  const internos = window.__TAURI_INTERNALS__;
  if (!internos || typeof internos.invoke !== "function") {
    return null;
  }
  let cancelar = null;
  const id = internos
    .invoke("plugin:event|listen", {
      event: nome,
      target: { kind: "Any" },
      handler: internos.transformCallback(aoReceber),
    })
    .then((valor) => {
      cancelar = valor;
    })
    .catch(() => {
      cancelar = null;
    });
  const guardado = id;
  return () => {
    guardado.then((valor) => {
      if (valor != null) {
        internos
          .invoke("plugin:event|unlisten", { event: nome, eventId: valor })
          .catch(() => {});
      }
      return cancelar;
    });
  };
}

if (typeof module !== "undefined" && module.exports) {
  module.exports = { invoke, ouvir };
}
