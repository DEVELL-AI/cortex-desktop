//! Ponte entre a janela e o Rust. Nenhuma regra de segurança vive aqui: só
//! validação de forma do que veio da interface e troca de mensagem de erro.
//! A UI nunca envia token nem conteúdo de arquivo por estes comandos.
//
// O `invoke` em si vem de `ponte.js` (window.__TAURI_INTERNALS__, porque
// `withGlobalTauri` é false). A normalização do código abaixo é duplicada em
// Rust (`core/src/pairing.rs`), que é quem vale: aqui só evitamos ida à rede
// com código obviamente errado.

/**
 * Normaliza o código de pareamento no lado da tela: ignora espaços e hifens,
 * passa a maiúsculas e só aceita o alfabeto do protocolo (A-Z sem I e O, 2-9).
 * Devolve { ok: true, code } ou { ok: false, motivo } para a tela avisar
 * antes da rede.
 */
function normalizarCodigo(entrada) {
  const limpo = String(entrada || "")
    .toUpperCase()
    .replace(/[\s-]/g, "");
  if (limpo.length !== 8) {
    return { ok: false, motivo: "length" };
  }
  for (const c of limpo) {
    const permitido = /[A-HJ-NP-Z2-9]/.test(c);
    if (!permitido) {
      return { ok: false, motivo: "char" };
    }
  }
  return { ok: true, code: limpo.slice(0, 4) + "-" + limpo.slice(4) };
}

/** Tirar o último componente de um caminho, para mostrar só a pasta-mãe. */
function nomeDaPasta(caminho) {
  const partes = String(caminho || "").split(/[\\/]/).filter(Boolean);
  return partes.length ? partes[partes.length - 1] : caminho;
}

if (typeof module !== "undefined" && module.exports) {
  module.exports = { normalizarCodigo, nomeDaPasta };
}
