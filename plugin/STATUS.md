# Status do plugin Computador local

Data: 2026-12-09

## Testes

Comando: `python3 -m pytest -q tests` dentro de `plugin/` (Python 3.12.16, pytest 9.2.0).

Resultado: **132 testes passando**.

## Três testes ajustados nesta rodada

1. `test_reconnect_with_token_replaces_old_connection` e 2. `test_new_pairing_revokes_the_previous_connection`
   falhavam com lista vazia em `drain(ws1)`, mas o `close` 4009/4001 chegava certo. Causa não era o servidor:
   a biblioteca cliente `websockets` 13.1 só entrega um quadro já recebido quando existe um `recv` pendente
   no momento do fechamento. Com `drain` chamado depois do fechamento, o JSON `error`/`revoked` era perdido no
   cliente. Corrigido com `spawn_drain()` em `tests/appsim.py`, que começa a ler antes da ação que derruba a
   conexão. O servidor não mudou.

3. `test_missing_subprotocol_is_closed` esperava fechamento 4400, mas sem `cortex-desktop.v1` no cabeçalho o
   aperto de mão é recusado antes disso, com HTTP 400 (comportamento da própria `websockets` quando o servidor
   exige o subprotocolo e o cliente não oferece). Virou `test_missing_subprotocol_is_rejected`, conferindo o
   HTTP 400. É o comportamento correto e mais restritivo: nada do protocolo é falado antes de o subprotocolo
   ser aceito.

## O que o plugin entrega

Ferramentas: `javis_app_list` (readonly), `javis_app_open` (safe), `javis_app_close`, `local_file_read`,
`local_file_write`, `local_file_list` (full).

Rotas HTTP: `POST pair`, `GET status`, `POST revoke`, `GET log` (registro visível no dashboard).

Nasce com `enabled: false`: só liga quando o dono ligar de propósito, e ao ligar abre o servidor do protocolo
em 127.0.0.1 (nenhuma porta exposta para fora).

## Pendente

- Instalar a pasta `computador-local/` no Cortex (passo de implantação, fora do repositório), com o plugin
  desligado, e ligar só na máquina do Master.
- Teste ponta a ponta com o app de verdade pareado, em Mac e Windows.
