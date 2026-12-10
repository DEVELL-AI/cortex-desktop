# Build do Cortex Desktop: macOS (.dmg) e Windows (.msi)

Documento do pipeline em `.github/workflows/build.yml`. Nada aqui foi executado:
o servidor de desenvolvimento e Linux, o workflow so roda em runner do GitHub, e
este repositorio e local (sem remoto, sem push, sem release). O que foi feito
hoje foi escrever e conferir o arquivo a mao; a conferencia automatica roda no
`ENTREGA-CI.sh`, quando houver Python.

## 1. Como o build dispara

| Gatilho | Quando |
| --- | --- |
| `push` de tag | tag no formato `v0.1.0`, `v1.2.3-beta.1` |
| `workflow_dispatch` | manual, pela aba Actions, com campo `version` opcional |

Permissoes do workflow: `contents: read`, nada mais. O pacote nao vira release;
fica anexado a execucao como artefato por 30 dias. Nao ha `git push`, nao ha
`gh release`, nao ha upload para servidor da Devell.

## 2. Jobs, em ordem

1. **`test`** (`ubuntu-22.04`): `cargo fmt --check` e
   `cargo test -p cortex-desktop-core --all-targets`, com a saida gravada em
   `app/cargo-test-core.txt` e anexada como artefato. E o mesmo comando do
   `ENTREGA-APP.sh`, agora dentro do CI.
2. **`build`** (`needs: test`, matriz com `fail-fast: false`):
   - `macos-14`, alvo `universal-apple-darwin`, bundle `dmg`: um `.dmg` que roda
     em Apple Silicon e em Intel.
   - `windows-2022`, alvo `x86_64-pc-windows-msvc`, bundle `msi`.

O empacotamento usa `tauri-apps/tauri-action@v0` com `projectPath: app` e
`args: --target <alvo> --bundles <tipo>`, sem bloco de release: o `.dmg` e o
`.msi` saem em `app/target/**/bundle/` e sobem como artefato.

Actions fixadas por tag de versao: `actions/checkout@v4`, `actions/cache@v4`,
`actions/upload-artifact@v4`, `dtolnay/rust-toolchain@stable`,
`apple-actions/import-codesign-certs@v3`, `tauri-apps/tauri-action@v0`.
`tauri-action` e a unica que usa tag movel (`v0`); no dia em que houver
assinatura paga, fixar por SHA do commit usado, para o build nao mudar sozinho.
O validador reprova `@main` e `@master`; fixar por SHA e decisao manual, e esta
registrada no item 6.

## 3. Assinatura: desligada enquanto nao existir certificado

Os dois blocos decidem por presenca de secret, e nao por variavel ligada a mao.
Assim o repositorio gera `.dmg` e `.msi` sem assinar hoje e passa a assinar no
dia em que os secrets forem criados.

### 3.1 Apple (macOS)

Passo `decidir assinatura e notarizacao Apple` le `secrets.APPLE_CERTIFICATE`:

- vazio: `enabled=false`, o build segue **sem assinar**. O macOS avisa que o app
  e de desenvolvedor nao identificado; instalar exige clicar com o botao direito
  e depois Permitir.
- preenchido: importa o `.p12` no chaveiro temporario do runner, escreve a chave
  da API de notarizacao em `~/private_keys/AuthKey_<KEY_ID>.p8` e exporta
  `APPLE_API_ISSUER`, `APPLE_API_KEY` e `APPLE_API_KEY_PATH` no ambiente dos
  passos seguintes.

O `tauri-action` assina quando recebe `APPLE_CERTIFICATE` e
`APPLE_CERTIFICATE_PASSWORD` no ambiente; a notarizacao usa a chave da API no
caminho exportado acima ou, na falta dela, `APPLE_ID` mais `APPLE_PASSWORD` mais
`APPLE_TEAM_ID`. Sem nenhum dos dois conjuntos, ele empacota sem assinar e
escreve o aviso no log.

### 3.2 Windows (MSI)

Passo `decidir assinatura Windows` le `secrets.WINDOWS_CERTIFICATE`: vazio,
`enabled=false` e o `.msi` sai sem assinar (o SmartScreen mostra "editor
desconhecido"). Preenchido, o `.pfx` em base64 e
`WINDOWS_CERTIFICATE_PASSWORD` vao para o `tauri-action`, que assina com
`signtool`. Token fisico (EV em hardware) nao existe num runner hospedado; nesse
caso o caminho e assinatura em maquina propria ou servico de assinatura em
nuvem, decisao futura.

## 4. Secrets necessarios (Settings > Secrets and variables > Actions)

Nenhum deles existe hoje. Sem eles o build continua funcionando, sem assinatura.

| Secret | Para que serve | Necessario para |
| --- | --- | --- |
| `APPLE_CERTIFICATE` | `.p12` do certificado Developer ID Application em base64 (`base64 -i cert.p12`) | assinar o `.dmg` |
| `APPLE_CERTIFICATE_PASSWORD` | senha do `.p12` | assinar o `.dmg` |
| `APPLE_SIGNING_IDENTITY` | nome da identidade, ex.: `Developer ID Application: Devell (TEAMID)` | notarizar |
| `APPLE_API_ISSUER` | issuer UUID da chave da App Store Connect | notarizar |
| `APPLE_API_KEY_ID` | Key ID da chave da App Store Connect | notarizar |
| `APPLE_API_KEY_P8` | conteudo do `AuthKey_XXXX.p8` em base64 | notarizar |
| `APPLE_ID` | e-mail Apple ID do time (alternativa a chave de API) | notarizar |
| `APPLE_PASSWORD` | senha de app desse Apple ID | notarizar |
| `APPLE_TEAM_ID` | Team ID de 10 caracteres | assinar e notarizar |
| `WINDOWS_CERTIFICATE` | `.pfx` de assinatura de codigo em base64 | assinar o `.msi` |
| `WINDOWS_CERTIFICATE_PASSWORD` | senha do `.pfx` | assinar o `.msi` |

Use **chave de API** (`APPLE_API_*`) ou **Apple ID mais senha de app**; os dois
caminhos estao no workflow, e a chave de API e a mais estavel.

## 5. Passo a passo, do zero ao pacote assinado

1. Criar conta Apple Developer Program (paga, anual) e, no portal, um
   certificado **Developer ID Application** com a chave privada exportada em
   `.p12`.
2. Comprar certificado de assinatura de codigo Windows (OV ou EV) de uma AC
   reconhecida; exportar `.pfx` com a chave privada.
3. Registrar os secrets da tabela acima no repositorio do GitHub que for criado.
4. Conferir `app/src-tauri/tauri.conf.json`: `bundle.targets` ja traz `dmg` e
   `msi`; `bundle.identifier` e `com.cortex.desktop`.
5. Rodar o workflow manualmente (`workflow_dispatch`) com `version` preenchida
   para um teste sem tag; baixar os dois artefatos.
6. Abrir o `.dmg` num Mac e o `.msi` num Windows e conferir a assinatura:
   `codesign -dv --verbose=4 "Cortex Desktop.app"` e `spctl -a -vvv` no Mac; no
   Windows, Propriedades do `.msi` > Assinaturas digitais.
7. So depois de assinar e notarizar com sucesso, criar a tag `v0.1.0` (tag local
   ainda nao dispara nada sem push).

## 6. Limites conhecidos, ditos sem enfeite

- **Nada disto rodou.** O servidor e Linux e nao tem Xcode nem Visual Studio
  Build Tools; o primeiro build real acontece no primeiro push para um
  repositorio GitHub, que esta proibido nesta fase.
- **`app/src-tauri` nunca foi compilado.** O nucleo `core` e testado no Linux,
  mas a casca Tauri depende de GTK/WebKit no Linux, de Xcode no Mac e de MSVC no
  Windows. E provavel que o primeiro runner acuse erro de API; o log vem no
  artefato e a correcao e no codigo, nao no workflow.
- **Icones**: o bundle exige `.icns` e `.ico`. O `ENTREGA-APP.sh` gera apenas o
  `32x32.png`; o workflow precisa que `app/src-tauri/icons/` ja tenha os outros,
  gerados por `cargo tauri icon` numa maquina com Rust. Sem isso o build falha
  no empacotamento, com "icon not found".
- **`Cargo.lock`**: o `tauri-action` roda `cargo build` no workspace `app`. O
  `Cargo.lock` precisa estar versionado, senao cada execucao resolve versoes
  diferentes e o cache do cargo fica inutil.
- **Assinatura EV em token** e **servico de assinatura em nuvem** nao tem
  suporte no workflow atual.
- **Atualizacao automatica**: nao existe. Sem canal de atualizacao definido pelo
  Master, o app nao busca versao nova.

## 7. Validacao local (como conferir sem rodar o GitHub)

```
python3 scripts/check_workflow.py .github/workflows/build.yml docs/build.md
python3 try_validate.py
```

O `check_workflow.py` traz um leitor YAML minimo e falha em: recuo errado, chave
duplicada, conteudo sobrando no fim, `uses:` sem versao ou em `@main`/`@master`,
`permissions: write-all`, `contents: write`, matriz sem macOS/Windows ou sem
`dmg`/`msi`, `build` sem `needs: test`, `cargo test` depois do empacotamento,
`if:` citando `steps.<id>` inexistente, secret usado no workflow e nao
documentado aqui, `git push`/`gh release` no arquivo e caractere vietnamita ou
travessao longo nos dois arquivos. O `try_validate.py` roda o validador no
arquivo real e em 12 copias com defeito, e exige que todas as 12 sejam
reprovadas.

## Extensão do navegador

A pasta `extension/` não tem build: é carregada direto em Chrome/Edge (`chrome://extensions`, Modo do desenvolvedor, "Carregar sem compactação"). A lógica pura é testada com Node 18+, sem dependências:

```
node --test extension/test/logic.test.js
```

## Terminal

O módulo `app/core/src/terminal.rs` (classificador de risco e executor) não depende do Tauri e é testado no Linux com `cargo test -p cortex-desktop-core terminal`. Os testes só usam `echo` e `sleep`: nenhum comando destrutivo é executado de verdade. A execução real no macOS (zsh) e no Windows (PowerShell) só é validada no roteiro manual em `reports/teste-do-master.md`, pois o CI cobre apenas o Linux.
