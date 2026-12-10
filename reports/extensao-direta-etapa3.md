# Etapa 3: extensão em modo direto (sem app)

Data: 2026-12-10. Versão da extensão e do plugin: 0.2.0.

## O que mudou

- Extensão: modo "Conectar direto ao servidor" no popup, ao lado do modo local (exclusivos). Conecta em `wss://<servidor>/desktop` como dispositivo `kind: "browser"` com só as 9 ferramentas `browser_*`. Pareamento por código `XXXX-XXXX`, token em `chrome.storage.local`, reconexão com espera exponencial, `chrome.alarms` de 30 s, `ping`/`pong`, reidratação ao acordar, `optional_host_permissions` e CSP revisada.
- Confirmações sensíveis feitas na própria extensão (`confirm.html`, notificação): 120 s, uso único, presas a aba+elemento, revogadas ao sair do grupo CORTEX.
- Servidor: `hello` com `kind` e `capabilities` (opcionais, compatível com o app), vaga por tipo, roteamento (app primeiro; extensão se não há app ou se o app responde `browser_not_connected`; `paused` nunca cai; ferramenta não `browser_*` nunca vai à extensão, erro `unsupported_by_device`), Origin `chrome-extension://` aceita só para `browser`, revogação por tipo (`?kind=`), painel lista "navegador" e traz o bloco "Opção sem app".
- Documentos: `protocol/PROTOCOL.md` (seção 13), `protocol/schema.json`, `protocol/BROWSER_BRIDGE.md` (seção 8), `extension/README.md`, roteiro do Master.

## Testes

- `python3 -m pytest -q` em `plugin/`: 209 passam (14 novos em `tests/test_browser_device.py`, 3 novos em `tests/test_plugin.py`).
- `node --test extension/test/*.test.js`: 26 passam (lógica local e `direct.test.js`).
- Rust não foi alterado: `cargo` não foi rodado.

## Não verificado

- A extensão em Chrome/Edge reais (service worker dormindo, CSP, permissões opcionais com `<all_urls>`, janela e notificação).
- Conexão ao servidor real (TLS, Cloudflare/proxy, Origin da extensão chegando ao hub).

## Riscos e decisões

- `host_permissions: <all_urls>` foi mantido (necessário para operar a aba escolhida); `optional_host_permissions` cobre o servidor, com possível aviso de sobreposição no Chrome (não verificado).
- A confirmação de 120 s depende da folga de 5 s do hub sobre o prazo do request; pedidos com `timeout_ms` menor que a resposta humana expiram no servidor (a extensão recebe `cancel`).
- A extensão não se revoga no servidor sozinha: "Desconectar" apaga o token local; remover da lista é pelo painel.
- Modo local e direto são exclusivos na extensão; com app e extensão direta no mesmo servidor, o app tem precedência.
