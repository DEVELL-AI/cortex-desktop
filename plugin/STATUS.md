# Status do plugin Computador local (rascunho)

Data: 2026-12-10, rodada de verificação do Líder Desktop.

## O que está pronto

`computador-local/` com `plugin.yaml` (`enabled: true`, `min_mode: full`), as seis ferramentas do protocolo de
apps/arquivos e as ferramentas complementares de terminal e navegador, além de `plugin.py`,
`protocol.py`, `pairing.py`, `hub.py`; `tests/` com `appsim.py`, `conftest.py`, `test_plugin.py`,
`test_protocol.py`, `test_pairing.py`, `test_hub.py`.

## Correções já embutidas no rascunho (não dependem mais de patch no script)

1. `hub.py`: alias explícito `PairingError = PairingError` logo depois do import. Sem ele, o `except PairingError`
   de `_handshake` levantava `NameError`, que o `except Exception` do `_handler` engolia: toda falha de pareamento
   ou de token fechava com 1011 sem `error`, em vez de `pairing_invalid`/`pairing_expired`/`token_invalid` (4401)
   ou `rate_limited` (4429).
2. `tests/test_hub.py`: a espera pela conexão antiga usa `drain(ws1, timeout=15)`, porque o kick da conexão
   substituída pode chegar depois do handshake da conexão nova.

## Teste de verdade (suite inteira, rodada final)

Comando: `python3 -m pytest -q tests` dentro de `plugin/` em /data/state/cortex-desktop (Python 3.12.16,
pytest 9.2.0, websockets 13.1). A rodada atual passou **232 testes**, sem falhas. Os arquivos
`pytest-plugin.txt` e `pytest-plugin-round.txt` são registros históricos de rodadas anteriores.

Antes dessa rodada, os 3 testes abaixo falhavam por motivo de TESTE, nao do servidor:

1. `test_reconnect_with_token_replaces_old_connection` e 2. `test_new_pairing_revokes_the_previous_connection`:
   `drain(ws1)` chamado depois do fechamento perde o JSON `error`/`revoked`, porque a biblioteca cliente
   `websockets` 13.1 so entrega quadro ja recebido quando existe um `recv` pendente no instante do fechamento.
   Correcao em `tests/appsim.py` (`spawn_drain()`) e nos dois testes, que passam a ler antes da acao que
   derruba a conexao. O servidor nao mudou.

3. `test_missing_subprotocol_is_closed` esperava 4400; sem `cortex-desktop.v1` o aperto de mao e recusado
   antes, com HTTP 400 (comportamento da `websockets` quando o servidor exige o subprotocolo). Virou
   `test_missing_subprotocol_is_rejected`, conferindo o HTTP 400 - mais restritivo e correto.

O bug do `PairingError` (except sem o nome no escopo do modulo em `hub.py`) ja estava corrigido pelo alias
`PairingError = PairingError` e esta coberto pelo teste novo de `test_auth_failure_never_closes_with_1011`.

## Pendente

- Teste de carga dentro do Cortex real: não autorizado nesta fase (nada de tocar o Cortex de produção).

## Entrega feita em 09/12/2026 (rodada com terminal)

- `computador-local/` (5 arquivos) e `tests/` (6 arquivos) gravados em `/data/state/cortex-desktop/plugin`,
  conferidos por md5 contra este rascunho, sem diferença.
- `PROTOCOL.md` e `schema.json` copiados para `/data/state/cortex-desktop/protocol/`, também idênticos.
- `pytest -q tests`: **232 passed** na rodada atual; os arquivos de saída históricos permanecem como evidência das
  rodadas anteriores.
- Commit `455b880` em `/data/state/cortex-desktop` (`plugin/` e `protocol/`) com o trailer
  `Co-Authored-By: Claude Sonnet 5.5 <anthropic@anthropic.com>`, sem push (o repo não tem remote).
- `plugin.yaml` segue `enabled: true`, conforme decisão registrada em 10/12/2026.
- `ENTREGA-PLUGIN.sh` simplificado: não reescreve mais `hub.py`/`test_hub.py` por sed. Aquele sed voltava o
  teste para `drain(ws1, timeout=15)`, que falha: a correção boa é `spawn_drain()`, já no rascunho.

## Observação de implantação (não afeta a fase 1)

O servidor fala `ws://` em `127.0.0.1`; o `wss` depende de proxy ou túnel na hora de implantar. Com o plugin em
`enabled: true`, a porta local do protocolo abre para permitir o pareamento; o acesso remoto depende do proxy ou
túnel seguro de implantação.
