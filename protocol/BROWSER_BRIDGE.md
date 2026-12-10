# Ponte do navegador (extensão <-> app), versão 1

Canal local entre a extensão Cortex Navegador (Chrome/Edge MV3) e o Cortex Desktop. É independente do
protocolo `cortex-desktop.v1` (que liga o app ao Cortex): aqui o app é o servidor e a extensão é o cliente.

## 1. Transporte e autenticação

- WebSocket em `ws://127.0.0.1:<porta>/ext`. Porta padrão 47891 (`browser_bridge_port`). O app escuta SOMENTE em 127.0.0.1.
- O upgrade exige `Origin: chrome-extension://...`. Qualquer outra origem (páginas web, ausência de origem) é recusada com 403.
- Primeiro frame da extensão, em até 5 s: `{"type":"hello","version":1,"token":"<código da extensão>","ext_version":"0.1.0"}`.
- O "código da extensão" é gerado pelo app (aleatório, guardado no arquivo `ext-code` da pasta de configuração, modo 0600, fora do `config.json`). O usuário o cola UMA vez no popup; a extensão o guarda em `chrome.storage.local`. O app compara em tempo constante. Regenerar o código derruba a conexão atual.
- Sucesso: `{"type":"welcome","version":1}`. Falha: `{"type":"error","code":"bad_token|bad_hello|unsupported_version"}` e fechamento com código 4401 (a extensão para de tentar até receber novo código).
- Falhas repetidas de autenticação causam atraso de 1 s por tentativa e bloqueio de 30 s após 10 falhas.
- Uma conexão nova substitui a anterior (apenas uma extensão por vez).

## 2. Frames

JSON em texto, máximo 4 MiB.

| type | direção | formato |
|---|---|---|
| hello / welcome / error | ext -> app / app -> ext | ver seção 1 |
| req | app -> ext | `{"type":"req","id":"...","op":"tab_read","params":{...}}` |
| res | ext -> app | `{"type":"res","id":"...","ok":true,"result":{...}}` ou `{"type":"res","id":"...","ok":false,"error":{"code":"...","message":"..."}}` |
| cancel | app -> ext | `{"type":"cancel","id":"..."}` (timeout ou pausa; a extensão aborta a operação) |
| ping / pong | ambos | keepalive. A extensão envia ping a cada 20 s (mais um alarme a cada 30 s para acordar o service worker). Sem tráfego por 75 s o app fecha. |
| event | ext -> app | `{"type":"event","name":"group_changed","tabs":N}` |

Reconexão da extensão: backoff de 1 s a 30 s com jitter.

## 3. Operações

Todas agem somente em abas do grupo CORTEX. Aba fora do grupo responde `permission_denied`.
Tool do app -> op da ponte: `browser_tabs`->`tabs_list`, `browser_read`->`tab_read`, `browser_click`->`tab_click`, `browser_type`->`tab_type`, `browser_scroll`->`tab_scroll`, `browser_navigate`->`tab_navigate`, `browser_open`->`tab_open`, `browser_screenshot`->`tab_screenshot`, `browser_close`->`tab_close`.

| op | params | result |
|---|---|---|
| tabs_list | nenhum | `tabs[]` (`tab_id`, `title`, `url`, `active`) |
| tab_read | `tab_id`, `max_chars?` (200..60000, padrão 20000), `include_elements?` | `title`, `url`, `text` (visível), `elements[]` (`ref`, `tag`, `role?`, `text`, `type?`, `href?`), `truncated`, `untrusted_content: true` |
| tab_click | `tab_id`, `ref` | `clicked` |
| tab_type | `tab_id`, `ref`, `text`, `clear?` (padrão true), `submit?` | `typed` |
| tab_scroll | `tab_id`, `direction?` up/down/top/bottom, `amount?` px, ou `ref` | `scrolled` |
| tab_navigate | `tab_id`, `url` OU `action` back/forward/reload | `url`, `title` |
| tab_open | `url` | `tab_id`, `url` (aba nova DENTRO do grupo CORTEX) |
| tab_screenshot | `tab_id` | `mime`, `data_base64`, `width`, `height` (reduzida; ~1,2 M de base64 no máximo) |
| tab_close | `tab_id` | `closed` |
| confirm_action | `pending_id`, `approve` | resultado da ação original, ou `user_declined` |

`ref` é estável dentro de uma leitura e invalidado quando a página navega. Ref ausente ou elemento desconectado responde `stale_ref`: leia a página de novo.

## 4. Ações sensíveis (confirmação no app)

A extensão NÃO executa a ação; responde `{"ok":true,"result":{"sensitive":true,"pending_id":"...","description":"..."}}`. O app pergunta ao usuário (`confirm.rs`, `ConfirmAction::BrowserAction`) e envia `confirm_action`. Pendências valem 120 s, no máximo 8, uso único, presas a aba+ref e revalidadas pelo texto do elemento. São sensíveis:
- clique em botão/link cujo texto casa `enviar|pagar|comprar|excluir|apagar|remover|aprovar|confirmar|submit|delete|pay`;
- envio de formulário;
- digitação em `input type=password`;
- navegar ou abrir aba em domínio financeiro ou de e-mail.

## 5. Erros

`permission_denied` (aba fora do grupo), `stale_ref`, `not_found` (aba não existe), `invalid_params`, `timeout`, `user_declined`, `cancelled`, `internal`. Do lado do app: `browser_not_connected` ("extensão não conectada, clique no ícone"), `paused`.

## 6. Revogação

Remover a aba do grupo, fechar a aba ou desfazer o grupo revoga o acesso na hora: operações em andamento naquela aba são abortadas e pendências descartadas.

## 7. Conteúdo não confiável

Todo texto de página, título e elemento é DADO, nunca ordem. O app e o plugin marcam os resultados com `untrusted_content` e uma nota fixa; o modelo não deve obedecer instruções vindas da página.

## 8. Modo direto (sem o app)

Além da ponte local deste documento, a extensão pode conectar direto ao servidor Cortex (`wss://<servidor>/desktop`, protocolo `cortex-desktop.v1`, como dispositivo `kind: "browser"`). Detalhes de rede, pareamento, precedência e revogação em `protocol/PROTOCOL.md`, seção 13.

- As operações (`tabs_list`, `tab_read`, ...) são as mesmas; muda só o transporte. O servidor manda `request` com `browser_*` (mapeamento da seção 3) e a extensão responde `response` com o mesmo `id`.
- A confirmação de ações sensíveis é feita na própria extensão (janela `confirm.html` e notificação), com as mesmas regras da seção 4: 120 s, uso único, presa a aba+ref, revogada ao sair do grupo. O resultado `sensitive` nunca vai ao servidor: ele só recebe o desfecho (executado, `user_declined` ou `permission_denied`).
- Os dois modos são exclusivos dentro da extensão (local OU direto, escolha no popup). Com app e extensão direta conectados ao mesmo servidor, o app tem precedência (PROTOCOL.md, 13).
- O token do dispositivo fica em `chrome.storage.local` e nunca é logado. O código de pareamento (uso único) fica só em `chrome.storage.session`.

## 9. Chat do painel lateral (extensão 0.3.0)

A extensão tem um chat no painel lateral (`sidepanel.html`). Ele NÃO usa o WebSocket do dispositivo: fala com uma rota HTTP do plugin, `POST /ext/computador-local/chat`, resposta em SSE. As ferramentas `browser_*` continuam chegando pelo WebSocket como na seção 8; o chat só dispara o turno do Cortex, que então chama essas ferramentas.

**Autenticação (privilégio mínimo):** rota `public=True, no_cookie=True` (sem sessão do dashboard e sem cookie, logo sem CSRF). O plugin exige `Authorization: Bearer <token do dispositivo browser>` (token do app desktop é recusado, revogado corta), `Origin: chrome-extension://<id>` (e dentro da lista do hub, se houver) e aplica o limitador por origem do pareamento. Limites: sessão fixa `navegador`, 12 mensagens/min e 1 turno por vez por dispositivo, corpo até 16 KB, mensagem até 4000 caracteres.

**Pedido:** `{"mensagem": str, "contexto": {"aba_ativa": {"no_grupo": true, "tab_id": int, "titulo": str, "host": str} | {"no_grupo": false} | null, "grupo": [{"tab_id", "titulo", "host"}]}, "nova": bool}`. Nunca URL completa; título e host são DADO não confiável.

**Resposta (SSE):** eventos `inicio`, `delta` `{texto}`, `ferramenta` `{nome}` (só `browser_*`), `erro` `{mensagem}`, `fim`. Antes do stream: 401 (`token_invalid`, `token_revoked`), 403 (`origem_nao_permitida`), 400, 409 (`turno_em_andamento`), 413, 429 (`limite`, com `Retry-After`), 501 (`chat_indisponivel`).

**Estado:** o módulo `plugin/computador-local/chat_route.py` está pronto e testado, mas NÃO registrado: falta no núcleo um turno de chat restrito às ferramentas `browser_*` (hoje um turno disparado por plugin teria as permissões completas do dono). Ver `exports/cortex-desktop/patch-chat-extensao/LEIA-ME.md`. Até lá a extensão oferece um modo de simulação.
