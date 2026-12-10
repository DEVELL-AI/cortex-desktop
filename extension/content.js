// Content script do Cortex. NÃO é declarado no manifest: o service worker injeta
// sob demanda, só em abas do grupo CORTEX. Fica ocioso até receber mensagem.
// Tudo que sai daqui é dado da página (não confiável): o app marca como tal.
(function () {
  "use strict";
  if (window.__cortexContent) return;

  const MAX_ELEMENTOS = 300;
  const refs = new Map(); // ref -> elemento (vale só nesta página; some ao navegar)
  let contador = 0;

  const SELETOR =
    'a[href], button, input, select, textarea, summary, [contenteditable=""], [contenteditable="true"],' +
    ' [role="button"], [role="link"], [role="checkbox"], [role="radio"], [role="tab"], [role="menuitem"],' +
    ' [role="switch"], [role="option"], [role="combobox"], [role="textbox"], [onclick]';

  function visivel(el) {
    const r = el.getBoundingClientRect();
    if (r.width < 1 || r.height < 1) return false;
    const css = getComputedStyle(el);
    return css.visibility !== "hidden" && css.display !== "none" && css.opacity !== "0";
  }

  function recortar(t, n) {
    t = String(t == null ? "" : t).replace(/\s+/g, " ").trim();
    return t.length > n ? t.slice(0, n - 1) + "…" : t;
  }

  function rotulo(el) {
    const tipo = (el.type || "").toLowerCase();
    if (tipo === "password") return recortar(el.getAttribute("aria-label") || el.placeholder || el.name || "", 80);
    const aria = el.getAttribute("aria-label");
    if (aria) return recortar(aria, 80);
    if (el.labels && el.labels.length) return recortar(el.labels[0].innerText, 80);
    if (el.tagName === "INPUT" && (tipo === "submit" || tipo === "button")) return recortar(el.value, 80);
    const t = recortar(el.innerText || el.textContent, 80);
    return t || recortar(el.placeholder || el.title || el.getAttribute("alt") || el.name || "", 80);
  }

  function descritor(el) {
    return {
      tag: el.tagName.toLowerCase(),
      type: (el.type || "").toLowerCase(),
      role: el.getAttribute("role") || "",
      text: rotulo(el),
      in_form: !!el.closest("form"),
    };
  }

  function lerPagina(p) {
    refs.clear();
    const saida = {
      title: document.title,
      url: location.href,
      text: recortar0(document.body ? document.body.innerText : "", p.max_chars),
      scroll: { y: Math.round(scrollY), height: document.documentElement.scrollHeight, viewport: innerHeight },
    };
    if (p.include_elements !== false) {
      const lista = [];
      for (const el of document.querySelectorAll(SELETOR)) {
        if (lista.length >= MAX_ELEMENTOS) {
          saida.elements_truncated = true;
          break;
        }
        if (!visivel(el)) continue;
        contador += 1;
        const ref = "e" + contador;
        refs.set(ref, el);
        const item = Object.assign({ ref }, descritor(el));
        if (el.tagName === "A" && el.href) item.href = recortar(el.href, 200);
        if (el.disabled) item.disabled = true;
        if (/^(checkbox|radio)$/.test(item.type)) item.checked = !!el.checked;
        if (item.type !== "password" && /^(INPUT|TEXTAREA|SELECT)$/.test(el.tagName) && !/^(checkbox|radio|submit|button)$/.test(item.type)) {
          item.value = recortar(el.value, 80);
        }
        lista.push(item);
      }
      saida.elements = lista;
    }
    return saida;
  }

  function recortar0(t, n) {
    t = String(t || "");
    return t.length > n ? t.slice(0, n) : t;
  }

  function achar(ref) {
    const el = refs.get(ref);
    if (!el) return { erro: { code: "stale_ref", message: "ref desconhecida ou página mudou" } };
    if (!el.isConnected) {
      refs.delete(ref);
      return { erro: { code: "stale_ref", message: "o elemento saiu da página" } };
    }
    return { el };
  }

  function definirValor(el, valor) {
    const proto = el.tagName === "TEXTAREA" ? HTMLTextAreaElement.prototype : HTMLInputElement.prototype;
    const setter = Object.getOwnPropertyDescriptor(proto, "value");
    if (setter && setter.set) setter.set.call(el, valor);
    else el.value = valor;
  }

  function digitar(el, texto, limpar, enviar) {
    el.scrollIntoView({ block: "center", inline: "nearest" });
    el.focus();
    if (el.isContentEditable) {
      if (limpar) el.textContent = "";
      document.execCommand("insertText", false, texto) || (el.textContent += texto);
    } else if (/^(INPUT|TEXTAREA)$/.test(el.tagName)) {
      definirValor(el, limpar ? texto : el.value + texto);
      el.dispatchEvent(new InputEvent("input", { bubbles: true, data: texto, inputType: "insertText" }));
      el.dispatchEvent(new Event("change", { bubbles: true }));
    } else {
      return { erro: { code: "invalid_params", message: "este elemento não aceita texto" } };
    }
    if (enviar) {
      const form = el.form || el.closest("form");
      if (form && form.requestSubmit) form.requestSubmit();
      else el.dispatchEvent(new KeyboardEvent("keydown", { key: "Enter", code: "Enter", bubbles: true }));
    }
    return { ok: { typed: true, length: texto.length } };
  }

  function rolar(p) {
    if (p.ref) {
      const r = achar(p.ref);
      if (r.erro) return r;
      r.el.scrollIntoView({ block: "center", behavior: "instant" });
    } else if (p.direction === "top") scrollTo(0, 0);
    else if (p.direction === "bottom") scrollTo(0, document.documentElement.scrollHeight);
    else scrollBy(0, (p.direction === "up" ? -1 : 1) * (p.amount || 600));
    return { ok: { scroll: { y: Math.round(scrollY), height: document.documentElement.scrollHeight, viewport: innerHeight } } };
  }

  function tratar(msg) {
    switch (msg.cmd) {
      case "read":
        return { ok: lerPagina(msg) };
      case "probe": {
        const r = achar(msg.ref);
        return r.erro ? r : { ok: { descriptor: descritor(r.el) } };
      }
      case "click": {
        const r = achar(msg.ref);
        if (r.erro) return r;
        r.el.scrollIntoView({ block: "center", inline: "nearest" });
        r.el.focus && r.el.focus({ preventScroll: true });
        r.el.click();
        return { ok: { clicked: true } };
      }
      case "type": {
        const r = achar(msg.ref);
        return r.erro ? r : digitar(r.el, String(msg.text), msg.clear !== false, msg.submit === true);
      }
      case "scroll":
        return rolar(msg);
      default:
        return { erro: { code: "invalid_params", message: "comando desconhecido" } };
    }
  }

  // Só aceita mensagem do próprio service worker da extensão.
  chrome.runtime.onMessage.addListener((msg, sender, responder) => {
    if (sender.id !== chrome.runtime.id || !msg || msg.__cortex !== true) return false;
    try {
      responder(tratar(msg));
    } catch (e) {
      responder({ erro: { code: "internal", message: recortar(e && e.message, 120) } });
    }
    return false;
  });

  window.__cortexContent = true;
})();
