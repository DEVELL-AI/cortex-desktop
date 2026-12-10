# Cortex Desktop

App de bandeja (macOS e Windows) que liga o computador do usuário ao Cortex OS. Com ele o Cortex abre
e fecha apps e lê e grava arquivos **no computador do usuário**, só dentro do que o usuário liberou.

Fase 1 do projeto: app de bandeja, pareamento por código, abrir/fechar/listar apps, ler/gravar/listar
arquivos em pastas liberadas, registro local e no dashboard.

## Estrutura

```
app/                 app Tauri (Rust + interface web)
  core/              núcleo sem Tauri: permissões, pausa, log, cofre, protocolo, comandos, cliente WebSocket
  src-tauri/         casca Tauri: bandeja, janela, cofre do sistema, confirmação na tela
  ui/                interface (HTML/CSS/JS puro), pt-BR e inglês
plugin/computador-local/   plugin do Cortex: servidor do protocolo, pareamento e ferramentas desktop_app_*/local_file_*
plugin/tests/              testes do plugin (pytest, WebSocket real em 127.0.0.1)
protocol/                  PROTOCOL.md e schema.json do protocolo v1
reports/                   relatórios de entrega
```

## Testes

Núcleo em Rust (roda em qualquer Linux, sem WebKit/GTK):

```
cd app && cargo test -p cortex-desktop-core
```

Plugin (Python 3.12 ou mais novo, com `pytest` e `websockets`):

```
cd plugin && python3 -m pytest -q tests
```

## Terminal (controle total, opcional)

A ferramenta `terminal` executa comandos de shell no computador. Vem DESLIGADA; ligar mostra um alerta forte e pede confirmação. Duas modalidades: "Avisar antes de cada comando" (padrão, você aprova ou nega o comando exato) e "Apenas executar" (segundo alerta). Em qualquer modalidade uma lista fixa fica bloqueada (apagar a raiz, formatar disco, mkfs, dd em dispositivo, fork bomb, shutdown e similares), e `sudo` e `curl|sh` sempre perguntam. Detalhes em `protocol/PROTOCOL.md` seção 5.2. Com o terminal ligado, o app e a bandeja mostram um aviso visível.

## Build do app

Precisa de Rust estável e das dependências de sistema do Tauri 2 (Xcode Command Line Tools no Mac,
Visual Studio Build Tools com C++ no Windows, WebView2 no Windows 10/11).

```
cd app && cargo tauri build
```

Sem assinatura de código por enquanto (versão interna). Instalador em `app/target/release/bundle/`.

## Segurança em uma linha

O app abre conexão **de saída** (wss) para o Cortex. A única porta aberta é a da extensão do navegador, só em 127.0.0.1 (aceita apenas origem `chrome-extension://` com o código da extensão). Pastas e apps
liberados são lista fechada, tudo fora dela é negado; ações sensíveis pedem confirmação na tela; o token
vive no Keychain (Mac) ou no Gerenciador de Credenciais (Windows), nunca em arquivo de configuração.

Detalhes: `protocol/PROTOCOL.md` e `specs/cortex-desktop-especificacao.md` no brain do Cortex.
