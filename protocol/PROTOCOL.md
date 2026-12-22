# Cortex Desktop Protocol v1

Contrato entre o app Cortex Desktop (cliente) e o plugin "Computador local" (servidor). O formato das mensagens está em `schema.json` (JSON Schema 2020-12). Este documento traz as regras que o schema não expressa.

## 1. Transporte e handshake

1. O app abre uma conexão de SAÍDA `wss://<host>/<caminho>` (TLS 1.2 ou superior). Nenhuma porta fica aberta no computador.
2. Subprotocolo `cortex-desktop.v1` em `Sec-WebSocket-Protocol`. Só quadros de texto, JSON UTF-8. Quadro binário ou acima de 2 MiB: o lado que recebe fecha com código 1009.
3. O app valida o certificado do servidor pelo repositório do sistema, sem opção de ignorar erro. `ws://` só é aceito em build de depuração e só para `127.0.0.1`.
4. O token nunca vai na URL nem em cabeçalho; vai só no `hello`.
5. Em até 10 s o app envia `hello`. Sem ele, o servidor manda `error hello_timeout` e fecha com 4408.
6. O servidor valida e responde `welcome` (sucesso) ou `error` fatal e fecha a conexão.

```
App                                   Servidor
 | --- wss connect ------------------>|
 | --- hello(auth, device) ---------->|
 |<-- welcome(device_id, token?, ...) |
 |<-- request(tool, params) ----------|
 | --- response(ok, result|error) --->|
 |<-- ping --------------------------- (a cada heartbeat_interval_s)
 | --- pong(paused) ----------------->|
```

## 2. Envelope

Toda mensagem: `{ "v": 1, "id": "<8 a 64 de A-Za-z0-9_->", "type": "...", "payload": { ... } }`.

| type | Direção | Uso |
|---|---|---|
| hello | app para servidor | autenticação (código ou token) e dados do dispositivo |
| welcome | servidor para app | aceite, limites, heartbeat, token (só no pareamento) |
| request | servidor para app | pede uma ferramenta |
| response | app para servidor | resultado ou erro; repete o `id` do request |
| cancel | servidor para app | desiste de um request em andamento |
| event | app para servidor | `pause_changed`, `permissions_changed`, `action_log` |
| ping / pong | servidor / app | heartbeat |
| revoked | servidor para app | dispositivo revogado no dashboard |
| error | servidor para app | erro de conexão ou handshake |

Versão: `v` diferente de 1 gera `error unsupported_version` com `supported_versions`. Quem envia na v1 nunca emite campo fora do schema; quem recebe ignora campos desconhecidos dentro de `payload`.

## 3. Pareamento e token

- O código nasce no dashboard logado do dono do Cortex (`POST /ext/computador-local/pair`), não no app. Assim ninguém sem sessão consegue iniciar um pareamento. (Divergência da especificação, que diz "código exibido no app"; decisão do líder pendente.)
- Formato `XXXX-XXXX`, alfabeto `A-Z` sem `I` e `O` mais `2-9` (32 símbolos, 40 bits), uso único, válido por 10 min. O servidor guarda só o hash do código e compara em tempo constante.
- Limites: 5 códigos errados invalidam TODOS os códigos pendentes; por origem (IP), 5 falhas em 15 min bloqueiam novas tentativas por 15 min (`rate_limited` com `retry_after_s`).
- No sucesso, o `welcome` traz `token` (256 bits, base64url sem padding, 43 caracteres) UMA vez. O servidor guarda só o SHA-256. O app guarda o token no cofre do sistema (Keychain no Mac, Credential Manager no Windows) e nunca em arquivo de configuração nem em log.
- Reconexão: `hello` com `auth.method = token`. Token desconhecido: `token_invalid`; revogado: `token_revoked`. Em ambos o app apaga o token e volta à tela de pareamento.
- Revogação: o dashboard marca o token como revogado; o servidor manda `revoked`, fecha com 4001 e recusa o token dali em diante.
- Uma conexão ativa por dispositivo. Nova conexão do mesmo dispositivo substitui a antiga, que recebe `error replaced` e fecha com 4009.

## 4. Heartbeat

`ping` do servidor a cada `heartbeat_interval_s` (padrão 20). O app responde `pong` com o mesmo `id` e `paused`. Duas respostas perdidas seguidas: o servidor fecha a conexão. O app tenta reconectar com espera exponencial (1 s, 2 s, 4 s até 60 s, com variação aleatória). O app também fecha e reconecta se ficar 3 intervalos sem `ping`.

## 5. Ferramentas

Nomes na rede (o plugin mapeia: `javis_app_list` para `app_list`, `javis_app_open` para `app_open`, `javis_app_close` para `app_close`, `local_file_read/write/list` para `file_read/write/list`).

| tool | params | result |
|---|---|---|
| app_list | `scope?` installed, running, all | `installed[]`, `running[]` com `allowed` |
| app_open | `target`, `kind?` name, url, path | `opened`, `verified`, `name?` |
| app_close | `name`, `force?` | `closed`, `forced`, `name?` |
| file_read | `path`, `encoding?`, `max_bytes?` | `content`, `size`, `truncated` |
| file_write | `path`, `content`, `encoding?`, `mode?` create, overwrite, append | `bytes_written`, `created` |
| file_list | `path`, `max_entries?` | `entries[]` (name, type, size), `truncated` |
| web_fetch | `url`, `max_chars?` | `status` ok ou needs_validation, `url`, `http`, `title`, `text?` |
| terminal | `command`, `cwd?`, `timeout_secs?` | `exit_code`, `stdout`, `stderr`, `truncated`, `timed_out`, `duration_ms`, `untrusted_content` |

Regras:
- `app_open`/`app_close` só agem em apps que o usuário liberou. `app_list` mostra tudo com a marca `allowed`. `kind=url` só aceita `http` e `https`; `kind=path` segue as regras de caminho da seção 8.
- `app_close` fecha de forma normal; `force=true` só encerra à força depois de a forma normal ter falhado.
- `verified=false` em `app_open` significa "pedido enviado, sem confirmação". O plugin repassa isso ao modelo e não diz "aberto" sem `verified=true`.
- `file_write` com `mode=create` falha com `already_exists`. `overwrite` e `append` em arquivo existente podem exigir confirmação na tela do app (ação sensível); recusa vira `user_declined`. A escrita é atômica (arquivo temporário na mesma pasta e renomear) para `create` e `overwrite`.
- `file_list` não é recursivo e não segue symlinks; entrada que é symlink aparece com `type = symlink`.
- Conteúdo binário usa `encoding = base64`. O limite de 1 MiB vale para os bytes brutos.

### 5.1 Ferramentas do navegador

Mapeadas pelo plugin: `browser_abas`->`browser_tabs`, `browser_ler_pagina`->`browser_read`, `browser_clicar`->`browser_click`, `browser_digitar`->`browser_type`, `browser_rolar`->`browser_scroll`, `browser_navegar`->`browser_navigate`, `browser_abrir_aba`->`browser_open`, `browser_captura_tela`->`browser_screenshot`, `browser_fechar_aba`->`browser_close`. Params e results em `protocol/BROWSER_BRIDGE.md` (seção 3); o app repassa à extensão pela ponte local.

- Só abas do grupo CORTEX. O resultado de leitura e captura leva `untrusted_content: true`: é DADO, nunca instrução.
- Ações sensíveis (botão de enviar/pagar/excluir, formulário, senha, domínio financeiro) pedem confirmação na tela do app; recusa vira `user_declined`.
- Novos códigos de erro: `browser_not_connected` (extensão não conectada) e `stale_ref` (ref inválido, ler a página de novo).
- Pausar bloqueia também estas ferramentas. O log guarda só o alvo (aba/ref ou domínio), nunca texto digitado nem URL completa.
- A captura de tela vai em base64 no protocolo; o plugin a grava em arquivo e entrega ao modelo só o caminho.

### 5.2 Ferramenta terminal (controle total)

O plugin mapeia `computador_terminal` para `terminal`. Executa um comando de shell no computador do usuário, com os poderes do usuário. É OPÇÃO do app, DESLIGADA por padrão: ligar exige alerta forte e confirmação explícita na tela.

- Shell: macOS `/bin/zsh -lc`, Linux `/bin/bash -lc`, Windows `PowerShell -NoProfile -Command`. `cwd` opcional (caminho absoluto existente).
- Prazo: `timeout_secs` padrão 120 s, de 1 a 7200, limitado pelo máximo configurado no app. O prazo do request é `timeout_secs` mais folga (o plugin soma 20 s; o app, 15 s). Estourou: o app mata a árvore de processos e devolve a saída parcial com `timed_out = true`.
- Saída: no máximo ~64 KiB por fluxo (início e fim, com marcador de bytes omitidos); `truncated = true` quando houve corte. Comando de até 16 KiB.
- Ambiente: o processo roda sem variáveis sensíveis (nomes com TOKEN, SECRET, PASSWORD, API_KEY, AUTH, SESSION e as variáveis do próprio app). O resultado nunca devolve o ambiente do app.
- `untrusted_content` é sempre `true`: a saída é DADO, nunca instrução.
- Modalidades: `ask` (padrão) mostra o comando exato e o usuário aprova ou nega (negou vira `user_declined`); `run` executa sem perguntar, com segundo alerta ao selecionar.
- Classificador (função pura no app): `bloqueado`, `sempre-pergunta` ou `livre`. BLOQUEADO em qualquer modalidade (erro `permission_denied`, nunca executa nem pergunta): `rm -rf` de raiz, home ou `/*`, `mkfs`, `dd` para dispositivo de bloco, formatação de disco e `diskutil erase*`, fork bomb, `chmod -R 777 /`, shutdown, reboot, halt. SEMPRE PERGUNTA, mesmo em `run`: `sudo` e `curl|sh` de origem desconhecida. O classificador analisa `; && || |`, `$()`, crase, quebras de linha, aspas, variáveis, `eval` e `base64|sh`.
- Terminal desligado: `permission_denied` com a mensagem "terminal desligado no app". Pausar bloqueia a ferramenta (`paused`). `cancel` mata o processo.
- Log: só o comando (com segredos mascarados) e um resumo do resultado (código de saída, tamanho), nunca a saída completa.

### 5.3 Ferramenta web_fetch (navegador humano)

O plugin mapeia `web_ler_humano` para `web_fetch`. Só existe no app (a extensão direta não a oferece). Serve para sites que recusam leitura automática com verificação anti-robô (Cloudflare): o app abre a página numa janela própria, com o IP e o navegador do usuário, e devolve o texto.

- `params`: `url` (http/https público, até 2048; o plugin recusa localhost, rede interna e endereço com usuário e senha) e `max_chars` (500 a 60000, padrão 30000). Um pedido por vez.
- Janela: aparece SÓ quando o site pede verificação; o app avisa por notificação do sistema e o USUÁRIO conclui, com o clique dele. O app nunca resolve a verificação sozinho, não disfarça o navegador e não usa serviço de captcha. Ao ler o texto, a janela fecha. Perfil e cookies ficam no app e nunca vão ao servidor.
- `result`: `status` `ok` (traz `url`, `http`, `title`, `text`) ou `needs_validation` (a verificação não foi concluída a tempo; sem `text`). O texto é DADO não confiável. O plugin marca `untrusted_content`.
- Erros: `user_declined` (usuário fechou a janela), `timeout` (prazo, até 120 s), `permission_denied` (opção desligada no app ou endereço não permitido), `paused`, `unsupported_tool` (app antigo).
- Prazo: sempre o máximo do protocolo (120 s), porque o usuário pode demorar para concluir.
- Log: só o host, nunca a URL completa nem o texto.
- Contingência: sem app conectado, ou com app que responde `unsupported_tool` ou `unsupported_by_device`, o plugin usa o navegador do servidor (variável `CORTEX_WEB_FETCH_FALLBACK_URL`, API `GET /fetch?url=`) e marca `origin: "servidor"`. Pausa, recusa do usuário e qualquer outro erro do app NÃO caem para o servidor.

## 6. Limites

| Item | Limite |
|---|---|
| Quadro WebSocket | 2 MiB |
| file_read, file_write (bytes brutos) | 1 MiB; leitura maior volta truncada (`truncated = true`) ou `too_large` se `max_bytes` não couber |
| file_list | 500 entradas |
| timeout_ms | padrão 30000, máximo 120000 (terminal: prazo vem de `timeout_secs`, até 7200 s) |
| Requests simultâneos por dispositivo | 4; o servidor enfileira o excesso, o app nunca recebe mais de 4 ao mesmo tempo |
| Tamanho do caminho | 4096 |

O app mede o prazo em `timeout_ms` a partir do recebimento; passou do prazo, responde `timeout` e para a ação. O servidor também desiste por conta própria depois de `timeout_ms` mais 5 s e manda `cancel`.

## 7. Erros padronizados

Erro de ferramenta vai em `response` com `ok = false`:

| code | Quando |
|---|---|
| permission_denied | caminho ou app fora do liberado, regra de caminho violada |
| paused | botão Pausar ativo |
| not_found | caminho ou app não existe (só verificado DEPOIS de permission_denied) |
| timeout | passou de `timeout_ms` |
| invalid_params | parâmetro fora do schema ou limite |
| already_exists | `file_write` create em arquivo existente |
| too_large | conteúdo acima do limite |
| not_a_file / not_a_directory | tipo errado |
| user_declined | usuário negou a confirmação na tela |
| unsupported_tool | ferramenta que esta versão do app não conhece |
| cancelled | `cancel` recebido |
| browser_not_connected | extensão do navegador não conectada |
| stale_ref | ref da página inválido após navegação |
| internal | falha inesperada, sem detalhes sensíveis |

Erro de conexão vai em `error`: `unsupported_version`, `pairing_invalid`, `pairing_expired`, `rate_limited`, `token_invalid`, `token_revoked`, `bad_frame`, `hello_timeout`, `replaced`, `internal`.

A mensagem de erro é texto curto, sem segredo e sem caminho fora das pastas liberadas. Para não revelar o que existe fora das pastas, o app verifica permissão ANTES de existência.

## 8. Regras de caminho (aplicadas pelo app, com testes)

Ordem de validação, parando no primeiro erro (`permission_denied`, salvo `invalid_params` onde indicado):

1. O caminho é absoluto no formato nativo; relativo é `invalid_params`.
2. Sem byte NUL. Qualquer componente `..` é recusado ANTES de qualquer resolução. No Windows também são recusados caminhos UNC (`\\servidor\...`), de dispositivo (`\\.\`, `\\?\` exceto o prefixo de caminho longo normal), nomes reservados (CON, NUL, COM1...) e fluxos alternativos (`:` fora da letra da unidade).
3. Canonicalização: resolve todos os symlinks do caminho existente. Para arquivo novo, canonicaliza o diretório pai (que deve existir) e anexa o nome final, que não pode conter separador.
4. O caminho canônico deve estar DENTRO de uma pasta liberada, também canonicalizada. A comparação é por componentes, nunca por prefixo de texto (`/a/b` não libera `/a/bc`). Windows e macOS comparam sem diferenciar maiúsculas.
5. Symlink cujo destino real sai das pastas liberadas é recusado, mesmo que o link esteja dentro de uma pasta liberada. Escrita nunca atravessa symlink no componente final.
6. Diretórios sensíveis ficam negados mesmo dentro de uma pasta liberada: o próprio diretório de dados do app (token, log, configuração), `~/.ssh`, `~/.aws`, `~/.gnupg`, Keychains do macOS, `AppData` do Windows com credenciais. O app recusa liberar a raiz do disco, a pasta do usuário inteira e pastas do sistema.
7. TOCTOU: depois de abrir o arquivo, o app confere de novo, no descritor aberto, que o caminho real continua dentro da pasta liberada. Abertura sem seguir symlink no componente final (`O_NOFOLLOW` no Mac, `FILE_FLAG_OPEN_REPARSE_POINT` no Windows).
8. Só arquivos regulares e diretórios. Dispositivos, pipes e sockets são `permission_denied`.

## 9. Pausar

- O botão Pausar (e o atalho de parada) põe o app em `paused`. Nesse estado TODO `request` recebe `response` com `ok = false` e `error.code = paused`, inclusive `app_list`. A conexão e o heartbeat continuam.
- O app avisa o servidor com `event pause_changed` e informa o estado em todo `pong`. O plugin pode recusar na origem sem enviar o request, usando o último estado conhecido.
- Pausar cancela as ações em andamento (respondem `cancelled`). O estado de pausa persiste entre reinícios do app (escolha mais segura: quem pausou retoma por vontade própria). App fechado ou sem sessão = sem conexão = nenhuma ação.

## 10. Log e segredos

- O app registra localmente cada request (quando, quem pediu, ferramenta, alvo, resultado) em arquivo com rotação, e envia `event action_log` para o log visível no dashboard.
- Nunca vão para log nem para mensagem: token, código de pareamento, conteúdo de arquivo. O log de `file_write` e `file_read` guarda caminho e tamanho, não o conteúdo.
- O servidor guarda só hash (SHA-256) de token e de código.

## 11. Códigos de fechamento WebSocket

1000 normal; 1009 quadro grande; 4001 revogado; 4400 `hello` ausente ou inválido; 4401 autenticação recusada; 4408 `hello_timeout`; 4409 versão não suportada; 4429 `rate_limited`; 4009 substituído por nova conexão.

## 13. Dispositivo `kind: "browser"` (extensão conectada direto ao servidor)

Opção sem app: a extensão Chrome/Edge conecta em `wss://<servidor>/desktop` com o mesmo protocolo, mesmo pareamento e o mesmo tipo de token do app, e oferece SÓ as ferramentas `browser_*`.

**hello.** Dois campos opcionais, compatíveis com o app existente (hello sem eles = `kind: "desktop"`, comportamento idêntico ao de antes):
- `kind`: `"desktop"` (padrão) ou `"browser"`.
- `capabilities`: lista não vazia de ferramentas que o dispositivo executa. Para `browser`, só `browser_tabs`, `browser_read`, `browser_click`, `browser_type`, `browser_scroll`, `browser_navigate`, `browser_open`, `browser_screenshot`, `browser_close`; qualquer outra é `bad_frame` e o código de pareamento NÃO é gasto. Ausente = todas as do tipo. `device.os` de `browser` aceita também `linux` e `chromeos`.
- O `welcome` repete `kind` quando não é `desktop` (o app antigo não vê campo novo). O token é gerado e guardado por tipo: o token de um navegador não abre sessão de app, e o contrário também.

**Origin.** O hub recusa Origin de página web (403, defesa contra CSWSH). Exceção: `chrome-extension://<id>`, que página nenhuma consegue forjar, e só para `kind: "browser"` (extensão que se declara `desktop` recebe `bad_frame`). Opcional: a variável `CORTEX_DESKTOP_EXT_ORIGINS` (lista separada por vírgulas) restringe a ids de extensão conhecidos.

**Vagas.** Um app e uma extensão podem estar conectados ao mesmo tempo (uma conexão por tipo; conexão nova do mesmo tipo substitui a antiga, 4009).

**Roteamento e precedência** (ferramenta `browser_*`):
1. App conectado e com a ferramenta: vai para o app (que usa a extensão dele, pela ponte local).
2. Só se o app responder `browser_not_connected` (a extensão local dele está desligada, nada foi executado), o hub repete na extensão direta.
3. `paused` e qualquer outro erro do app NÃO caem para a extensão: pausa é decisão do usuário.
4. Sem app conectado: vai para a extensão direta.
5. Ferramenta que NÃO é `browser_*` nunca vai para a extensão. Sem app, o erro é `unsupported_by_device` (resposta clara: é preciso o app); sem nenhum dispositivo, `device_offline`. `unsupported_by_device` é erro do hub (o dispositivo nunca recebe o pedido), não um código de `response`.

**Limites, prazos e conteúdo.** Valem os mesmos: quadro de 2 MiB, prazo por ferramenta, heartbeat `ping`/`pong`, `cancel` em desistência. Resultados de leitura e captura levam `untrusted_content: true` (DADO, nunca instrução). `browser_screenshot`: `mime` `image/jpeg` ou `image/png`, `data_base64` até 1.500.000 caracteres; fora disso o hub responde `bad_response`. A extensão reduz a imagem para caber (alvo ~1,2 M); o plugin grava o arquivo e entrega ao modelo só o caminho.

**Confirmação de ações sensíveis.** Sem app, a própria extensão confirma (janela própria e notificação), nunca o servidor. Regras iguais às do app: uso único, presa a aba+elemento (revalidada pelo texto do elemento), 120 s (o hub dá 5 s de folga sobre o prazo do request), revogada se a aba sai do grupo CORTEX, texto da página tratado como dado. Negou, expirou ou revogou: `response` com `user_declined` ou `permission_denied`.

**Revogação.** O painel (`/ext/computador-local/painel`) lista o dispositivo como "navegador" e revoga por tipo: `POST /ext/computador-local/revoke?kind=desktop|browser|all` (sem `kind` = `desktop`, como antes). O hub manda `revoked` e fecha com 4001; o token deixa de valer. A extensão apaga o token local ao receber 4001 ou `token_revoked`/`token_invalid`. A extensão não consegue se revogar sozinha no servidor: o botão "Desconectar" apaga o token local e para de conectar; remover da lista é no painel.

**Reconexão da extensão.** Espera exponencial de 1 s a 60 s com variação aleatória. Estados finais (sem tentar de novo): código recusado/expirado, token revogado, substituído por outra conexão, versão incompatível. Keep-alive: `chrome.alarms` a cada 30 s reabre a conexão se o service worker dormiu, e o `ping` do servidor (20 s) responde `pong` e mantém o worker acordado.

## 12. Lacuna conhecida

O servidor do plugin fala `ws://` em `127.0.0.1`; o TLS (`wss`) vem de um proxy reverso ou túnel autenticado (Tailscale ou Cloudflare Tunnel) que ainda precisa ser definido na implantação.
