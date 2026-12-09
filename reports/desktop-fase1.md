# Cortex Desktop: entrega da fase 1

Data: 2026-12-09
Responsável: Líder Desktop
Repositório: `/data/state/cortex-desktop` (git local, sem remoto, sem push)

## 1. O que existe agora

| Parte | Onde | Estado |
|---|---|---|
| Núcleo Rust sem Tauri | `app/core` (14 módulos, ~5.500 linhas) | **compila e passa nos testes** |
| Casca Tauri (bandeja, janela, cofre, confirmação) | `app/src-tauri` | escrita, **sintaxe conferida, ainda sem compilar** |
| Interface pt-BR e inglês | `app/ui` (HTML, CSS, JS puro) | escrita, sem bundler |
| Protocolo v1 (documento e schema) | `protocol/PROTOCOL.md`, `protocol/schema.json` | fechado |
| Plugin "Computador local" no Cortex | `plugin/computador-local` | **132 testes passando** |
| Testes do plugin | `plugin/tests` | verdes |

Cobre os quatro itens do critério de pronto da fase 1: pareamento por código, abrir/fechar/listar apps,
ler/gravar arquivo liberado e registro das ações.

## 2. Testes (resultado real desta rodada)

```
cd app && cargo test -p cortex-desktop-core
   test result: ok. 134 passed; 0 failed   (doc-tests: 0)

cd plugin && python3 -m pytest -q tests
   132 passed
```

Os dois números são de execução desta sessão, não estimativa.

## 3. Três defeitos achados e corrigidos hoje

1. **`app/core/src/client.rs` não compilava.** `tokio-tungstenite` 0.24 mudou `WebSocketConfig` de métodos
   para campos: `.max_message_size(...)` virou `max_message_size: Some(...)` na struct. Corrigido; era erro
   de compilação, não de lógica.
2. **Falha de segurança em `validate_server_url`.** A exceção de build de depuração aceitava qualquer
   endereço que começasse com `ws://127.0.0.1`, então `ws://127.0.0.1.exemplo.com` (domínio de terceiro)
   passava. Agora o host é comparado inteiro (`127.0.0.1` ou `[::1]`), com teste novo
   `loopback_prefix_is_not_loopback`.
3. **Teste do plugin acusava o servidor sem culpa.** `drain(ws1)` voltava vazio porque a biblioteca cliente
   `websockets` 13.1 só entrega quadro já recebido se houver `recv` pendente no fechamento. Passou a usar
   `spawn_drain()` antes da ação que derruba a conexão. O terceiro caso (`subprotocolo` ausente) virou
   `test_missing_subprotocol_is_rejected`: sem `cortex-desktop.v1` no cabeçalho o aperto de mão é recusado
   com HTTP 400, antes de qualquer mensagem do protocolo.

## 4. O que ainda NÃO está provado

- **`app/src-tauri` nunca foi compilado.** Esta máquina não tem GTK/WebKit nem Xcode. O que foi feito:
  `rustfmt --check` nos oito arquivos (sintaxe válida) e revisão de API. O type-check de verdade só sai
  numa máquina de build.
- **Nenhum teste em Mac ou Windows.** O critério de pronto pede testes passando nos dois; aqui só rodou
  Linux (núcleo puro e plugin).
- **Nada de ponta a ponta.** App pareado de verdade falando com o plugin ligado no Cortex ainda não rodou.
- **Plugin não está instalado no Cortex.** A pasta `computador-local/` está no repositório e nasce com
  `enabled: false`. Instalar é passo de implantação, feito de propósito, fora deste repositório.

## 5. Ambiente de execução (para reproduzir)

A máquina não tinha Rust nem compilador C. Para conseguir rodar os testes de verdade foram instalados,
fora do repositório e sem tocar no Cortex de produção: `rustup` (perfil mínimo) em `~/.cargo`, e o pacote
Python `ziglang` usado como `cc`/`ar` (wrapper `/tmp/zcc` traduz o triple
`x86_64-unknown-linux-gnu` para o do zig, porque a imagem não tem glibc de desenvolvimento). Não ficou
nada disso versionado: o repositório continua compilando com `cargo` normal em Mac e Windows.

## 6. Decisões que continuam com o Master

1. Conta Apple Developer e certificado Windows (assinatura e notarização): quem providencia e quando.
2. Quando instalar o plugin no Cortex e em qual máquina ligar primeiro.
3. Canal de atualização automática no repositório da Devell.

## 7. Próximos passos, em ordem

1. Compilar `app/src-tauri` numa máquina com Xcode e noutra com Visual Studio Build Tools; corrigir o que
   o compilador apontar e gerar `.dmg` e `.msi` internos.
2. Teste de ponta a ponta: plugin ligado na máquina do Master, app pareado, `javis_app_list`,
   `javis_app_open`, `local_file_write` e `local_file_read`.
3. Revisor de segurança em cima do transporte e do cofre com o app compilado.
4. Só depois: assinatura de código e atualização automática.
