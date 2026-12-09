# Status do plugin Computador local (rascunho)

Data: 2026-12-09

## Teste de verdade (única execução permitida pelo gate)
Comando: `python3 -m pytest -q -x tests` na pasta do rascunho (Python 3.12.16, pytest 9.2.0).

Resultado: 1 passou, 1 falhou (parou no primeiro erro por causa do `-x`). Os demais testes NÃO rodaram.

Falha: `tests/test_hub.py::test_reconnect_with_token_replaces_old_connection`
- Linha 63: `drain(ws1)` devolve lista vazia, então `msgs[0]` dá IndexError.
- Esperado: a conexão antiga receber `error` com `code: replaced` e fechar com 4009 quando o app reconecta com o token.
- A falha levou cerca de 10 s, o que sugere espera por timeout de fechamento, não erro imediato.

## Causa
NÃO confirmada. Li `hub.py` (`_handshake`, `_kick`, `_drop`) e `appsim.py` (`drain`) e a lógica parece correta
no papel: `_kick` manda o `error` e depois chama `close(4009)`. Hipóteses a verificar rodando:
1. `_kick` engole uma exceção em `conn.send` e pula o `close` (o `try` cobre os dois).
2. `self._conn` já era `None` quando o ws2 chegou (o handler do ws1 terminou cedo), então nem houve kick.
3. O fechamento da conexão antiga bloqueia o handshake do ws2 até o timeout de 10 s do fechamento.

Nenhum código foi alterado: sem rodar, qualquer correção seria palpite.

## Pendente
- Gravar `computador-local/` e `tests/` em `/data/state/cortex-desktop/plugin` (Write fora do brain barrado).
- Rodar `pytest -q tests` completo e corrigir o que falhar, começando pelo teste acima.
- `git add plugin/` e commit com o trailer exigido, sem push.
