/* Estado dos botoes de pausa na tela. A fonte da verdade e o Rust: aqui so
   se deriva a acao a partir do `paused` do retrato, nunca do texto visivel
   (que muda com o idioma e com o CSS). */

/**
 * Deriva o alvo do botao Pausar/Retomar.
 * `paused` vem de snap.paused (booleano do Rust).
 * Devolve { rotulo: "pause" | "resume", enviar: <novo valor de paused> }.
 */
function alvoPausa(pausado) {
  const atual = pausado === true;
  return {
    rotulo: atual ? "resume" : "pause",
    enviar: !atual,
  };
}

if (typeof module !== "undefined" && module.exports) {
  module.exports = { alvoPausa };
}
