# Cortex Desktop: entrega da fase 1

Data da rodada: 2026-12-10

Responsável: Líder Desktop

Repositório: `/data/state/cortex-desktop`

## Resultado

O plugin está verde nesta rodada e a sonda de protocolo registrada continua cobrindo pareamento, ferramentas, pausa e retomada. O núcleo Rust tem uma última execução verde registrada no commit de testes, mas não pôde ser reexecutado agora porque o binário `cargo` não está disponível nesta máquina. O app Tauri está revisado e formatado, mas o build completo continua não provado porque esta máquina não tem o toolchain Rust nem as bibliotecas GTK/WebKit.

## Testes reproduzidos

Última execução verde registrada do núcleo, executada dentro de `app/`:

```sh
CC=/tmp/zcc AR=/tmp/zcc CARGO_TARGET_X86_64_UNKNOWN_LINUX_GNU_LINKER=/tmp/zcc RUSTFLAGS='--cfg getrandom_backend="linux_raw"' PATH=$HOME/.cargo/bin:$PATH cargo test -p cortex-desktop-core
```

Resultado registrado no commit `d6d24be`: **255 passed, 0 failed, 0 ignored**, mais 0 doc-tests. Não foi possível chamar esse comando nesta rodada: `cargo` não foi encontrado no `PATH`, e os wrappers temporários `/tmp/zcc` e `/tmp/zar` também não existem mais. Portanto, 255 é histórico, não um número novo desta rodada.

Comando do plugin, executado agora dentro de `plugin/`:

```sh
python3 -m pytest -q tests
```

Resultado real desta rodada: **232 passed, 0 failed**, em 9,17 s. Há apenas o aviso de depreciação do `pytest-asyncio` sobre `asyncio_default_fixture_loop_scope`.

## Sonda de ponta a ponta

Script reproduzível no repositório: `scripts/probe-e2e.py`.

Resultado real desta rodada da sonda atualizada:

- pareamento pela rota `pair` e `welcome` com token;
- `desktop_app_list` -> `app_list` -> texto JSON;
- `desktop_app_open` -> `app_open` -> `[done]`;
- `desktop_app_close` -> `app_close` -> `[done]`;
- `local_file_read` -> `file_read` -> texto JSON com conteúdo marcado como dado;
- `local_file_write` -> `file_write` -> texto JSON com bytes gravados;
- `local_file_list` -> `file_list` -> texto JSON com entradas;
- pausa pelo evento `pause_changed`: resposta `paused` e **nenhum request enviado**;
- retomada pelo evento `pause_changed`: request voltou a ser enviado e respondido;
- rota `log`: **8 entradas** ao final do cenário.

O cenário usa o mesmo carregamento do plugin e o mesmo WebSocket real local usado pelos testes. Ainda não é o app Tauri compilado falando com um Cortex em execução. A sonda histórica fora do repositório estava obsoleta nos metadados HTTP e nos nomes antigos de ferramenta; a sonda versionada foi corrigida para a API atual.

## Revisão Tauri 2 e formatação

Última revisão registrada: `PATH=$HOME/.cargo/bin:$PATH cargo fmt --check` passou antes desta máquina perder o
toolchain Rust. Não foi reexecutada nesta rodada.

A revisão estática conferiu:

- `tauri`, `tauri-build` e `tauri-plugin-dialog` na linha 2;
- schema de configuração Tauri 2, `frontendDist: ../web`, bundle `dmg` e `msi`;
- ícones `icon.icns`, `icon.ico`, PNGs referenciados e presentes;
- os 14 comandos registrados em `generate_handler!` correspondem às funções `#[tauri::command]`;
- uso coerente de `Builder`, `setup`, `manage`, `State`, `AppHandle`, `Emitter`, `DialogExt` e `tauri::async_runtime`.

`git diff -- app/Cargo.lock` ficou vazio nesta rodada: não há alteração de lockfile pendente em relação ao estado versionado.

O diagnóstico com o wrapper C usado nos testes foi:

```sh
CC=/tmp/zcc AR=/tmp/zcc CARGO_TARGET_X86_64_UNKNOWN_LINUX_GNU_LINKER=/tmp/zcc RUSTFLAGS='--cfg getrandom_backend="linux_raw"' PATH=$HOME/.cargo/bin:$PATH cargo check -p cortex-desktop
```

Ele para no build script de `glib-sys v0.22.11` e `gobject-sys v0.22.9`, porque `pkg-config` e as bibliotecas de sistema `glib-2.0`/GTK/WebKitGTK não existem nesta máquina. Não apareceu erro de código Rust antes desse bloqueio. Nenhum pacote de sistema foi instalado.

## Não provado nesta máquina

- `app/src-tauri` compilado e aberto com o runtime Tauri;
- `cargo test -p cortex-desktop-core` reexecutado nesta rodada, pois `cargo` não está instalado/disponível;
- build nativo em Mac com Xcode;
- build nativo em Windows com Visual Studio Build Tools e WebView2;
- pareamento manual do binário Tauri com um Cortex real;
- assinatura e geração final de artefatos distribuíveis.

## Pendências que dependem do Master

1. Executar o roteiro [teste-do-master.md](teste-do-master.md) em um Mac ou Windows e abrir o túnel necessário até o Cortex.
2. Autorizar o acesso do plugin **Computador local** no Cortex de produção, se ele ainda não estiver habilitado nesse ambiente.
3. Providenciar conta Apple Developer paga e certificado Windows quando a entrega precisar de assinatura e notarização.

O caminho manual curto, incluindo compilação, rota `pair`, pareamento, permissões, seis chamadas, log e desfazimento, está em [reports/teste-do-master.md](teste-do-master.md).
