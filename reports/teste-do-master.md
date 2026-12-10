# Teste manual do Cortex Desktop, fase 1

Use uma máquina Mac ou Windows para este teste. O plugin deve estar instalado no Cortex e está ligado por decisão
registrada no manifesto. A conexão só fica utilizável depois do pareamento do app.

1. No Mac, instale Xcode Command Line Tools. No Windows, instale Visual Studio Build Tools com C++ e WebView2. Na raiz do repositório, compile:

   ```sh
   cd app
   cargo tauri build
   ```

   Se `cargo tauri` não existir, instale o Tauri CLI 2 uma vez com `cargo install tauri-cli --version "^2"` e repita o comando. Abra o instalador gerado em `app/target/release/bundle/`.

2. No Cortex, instale o pacote `plugin/computador-local` e reinicie o Cortex. Confirme que o plugin **Computador local** está habilitado antes de continuar.

3. Com a sessão do dono aberta no dashboard, emita um código pelo endpoint:

   ```sh
   curl -b COOKIES_DA_SESSAO -X POST https://SEU-CORTEX/ext/computador-local/pair
   ```

   Guarde `code` e `endpoint`. Se o Cortex estiver em outro servidor, o endpoint precisa estar acessível pelo Mac ou Windows via túnel/proxy seguro. O plugin escuta localmente em `127.0.0.1` por padrão.

4. Abra o Cortex Desktop. Informe a URL `wss://` do endpoint publicado pelo Cortex e o código de oito caracteres. Confirme que o estado muda para conectado e que o app aparece como pareado no dashboard.

5. No Cortex Desktop, libere uma pasta temporária de teste e um app instalado, por exemplo TextEdit no Mac ou Notepad no Windows. Não libere sua pasta pessoal inteira.

6. No chat do Cortex, como dono, execute nesta ordem:

   - `desktop_app_list` e confirme o app liberado na lista.
   - `desktop_app_open` com o nome exato do app e confirme a abertura.
   - `local_file_write` para `PASTA_LIBERADA/cortex-desktop-probe.txt`, com conteúdo curto e modo `create`.
   - `local_file_read` para o mesmo caminho e confirme que o texto retornado é igual.
   - `local_file_list` para `PASTA_LIBERADA` e confirme o arquivo na lista.
   - `desktop_app_close` com o nome exato do app e confirme o fechamento.

   Abra o registro no Cortex Desktop e confirme as ações, sem conteúdo de arquivo no log. Acione **Pausar**, repita uma chamada e confirme a resposta de pausa; acione **Retomar** e confirme que uma nova chamada volta a funcionar.

7. Para desfazer o teste, apague manualmente o arquivo de probe, remova a pasta e o app da lista liberada, use **Esquecer este dispositivo** no Cortex Desktop, revogue o pareamento pela rota `POST /ext/computador-local/revoke` e desligue o plugin no Cortex. Feche o app e remova o instalador se não precisar mais dele.

## O que este roteiro não substitui

Ele ainda precisa ser executado em um Mac e em um Windows reais. A assinatura Apple Developer e o certificado Windows são necessários apenas para distribuição assinada, não para este teste interno.


## Navegador (extensão Cortex Navegador)

Pré-requisito: Cortex Desktop pareado e rodando, plugin Computador local atualizado, Chrome ou Edge.

1. No Cortex Desktop, na seção do navegador, confirme que a ponte está ativa e copie o código da extensão.
2. No navegador, `chrome://extensions`, Modo do desenvolvedor, **Carregar sem compactação**, pasta `extension/`.
3. Clique no ícone, cole o código UMA vez e salve. O popup e o app devem mostrar "conectado". Feche e reabra o navegador: deve reconectar sem pedir o código.
4. Abra o PasDeChat já logado, clique no ícone da extensão e em **Liberar esta aba**. A aba deve entrar no grupo CORTEX.
5. No chat do Cortex, peça: "liste minhas abas do navegador" (só a aba do grupo deve aparecer) e "leia a página do PasDeChat e resuma" (título, texto e elementos).
6. Peça para abrir um site novo (ex.: https://example.com). Deve abrir em NOVA aba dentro do grupo CORTEX.
7. Arraste a aba do PasDeChat para fora do grupo (ou feche-a) e peça de novo uma leitura: deve ser negada (aba fora do grupo). Uma ação em andamento deve parar.
8. Ação sensível: numa aba liberada com formulário de teste, peça para clicar num botão "Enviar" ou digitar num campo de senha. O Cortex Desktop deve abrir a confirmação; negue e confira `user_declined`; repita e aprove.
9. Liberar uma aba de banco ou e-mail deve mostrar aviso na extensão.
10. Acione **Pausar** no app e repita um pedido: deve responder pausa. Em **Regenerar código**, a extensão deve cair e só voltar com o código novo.
11. Confira o registro do app: só alvos (aba/ref ou domínio), sem texto digitado.

Não verificado por automação: o funcionamento real da extensão no Chrome/Edge, a interface no app Tauri e a ligação ponta a ponta.
