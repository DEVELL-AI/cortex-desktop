# Cortex Navegador (extensão Chrome/Edge)

Permite que o assistente Cortex opere o seu navegador real, já logado, mas SOMENTE nas abas que você liberar. Funciona de dois jeitos: com o app Cortex Desktop (ponte local) ou conectada DIRETO ao servidor Cortex, sem instalar app nenhum.

## Chat no painel lateral (0.3.0)

Conectado direto ao servidor, clicar no ícone da extensão abre um chat no painel lateral do Chrome. Nele você conversa com o Cortex sobre a aba atual ou as abas do grupo CORTEX (ex.: "leia esta página", "clique em Entrar", "abra tal site numa nova aba"). O painel mostra a aba atual, se ela está no grupo CORTEX (com botão para liberar ou tirar), as abas do grupo, o histórico simples da conversa e o estado da conexão. Desconectado, o ícone abre o popup de pareamento; o botão **Ajustes** do painel abre os ajustes numa janela.

- Só o modo direto tem chat. O histórico fica apenas neste navegador (`chrome.storage.local`, até 40 mensagens); **Apagar histórico** e **Nova** limpam.
- A extensão envia ao servidor só o texto que você digitou, o título e o host das abas do grupo (nunca a URL completa) e, para a aba atual, só se ela estiver no grupo. O token do dispositivo vai no cabeçalho `Authorization` e nunca é exibido.
- **Estado do servidor:** a rota de chat (`/ext/computador-local/chat`) ainda depende de um patch no núcleo do Cortex (turno de chat restrito às ferramentas `browser_*`). Sem ele o painel avisa "o servidor ainda não habilitou o chat" e oferece o **modo de simulação** (faixa vermelha, respostas fictícias, nada sai do navegador). Detalhes em `exports/cortex-desktop/patch-chat-extensao/LEIA-ME.md`.
- Permissão nova: `sidePanel`. Requer Chrome 116 ou superior.

## Opção sem app: instale só a extensão (modo direto)

1. Baixe `Cortex-Extensao-Chrome.zip` e descompacte numa pasta que você vai manter (não apague depois).
2. No Chrome ou Edge, abra `chrome://extensions` (ou `edge://extensions`), ligue o **Modo do desenvolvedor** e clique em **Carregar sem compactação**, escolhendo a pasta descompactada.
3. No Cortex (navegador), abra `/ext/computador-local/painel` e clique em **Gerar código**. O código tem o formato `XXXX-XXXX`, vale 10 minutos e só funciona uma vez.
4. Clique no ícone da extensão, escolha **Conectar direto ao servidor (sem app)**, confira o endereço (padrão `https://cortex.loginx.tech`), cole o código e clique em **Parear e conectar**. O Chrome pede permissão para falar com o servidor: aceite.
5. O popup mostra "Conectado direto ao servidor do Cortex". O painel passa a listar o dispositivo como **navegador**.
6. Numa aba já logada, clique em **Liberar esta aba**. Só as abas do grupo CORTEX ficam visíveis.
7. Para sair: **Desconectar e esquecer este navegador** (apaga o token local) e, no painel, **Revogar** o navegador. Revogar no painel derruba a conexão na hora.

Neste modo a extensão só oferece as ferramentas do navegador. Abrir apps, arquivos e terminal continuam exigindo o app Cortex Desktop. Se o app e a extensão estiverem conectados ao mesmo tempo, o app atende primeiro.

Ações sensíveis (enviar, pagar, excluir, senha, banco ou e-mail) são confirmadas numa janela da própria extensão, que vale por 2 minutos, uma vez, para aquela aba e aquele elemento. Se a aba sair do grupo, a confirmação cai.

## Instalação com o app (modo local)

1. Abra o Cortex Desktop, vá na seção do navegador e copie o **código da extensão**.
2. No Chrome ou Edge, abra `chrome://extensions` (ou `edge://extensions`) e ligue o **Modo do desenvolvedor**.
3. Clique em **Carregar sem compactação** e escolha esta pasta `extension/`.
4. Clique no ícone da extensão, cole o código UMA vez e salve. O popup mostra "conectado".
5. Se mudou a porta no app (padrão 47891), ajuste no popup.

## Uso

- Numa aba já logada, clique no ícone e em **Liberar esta aba**. Ela entra no grupo de abas **CORTEX** (cor própria).
- Só as abas do grupo são visíveis e controláveis. Quando o assistente abre uma página nova, ela abre em aba nova dentro do grupo.
- Para revogar: tire a aba do grupo ou feche-a (ou use o botão do popup). O acesso cai na hora e qualquer ação em andamento naquela aba para.
- Ao liberar aba de banco, pagamento ou e-mail, a extensão avisa e pede confirmação (aviso, não bloqueio).

## Ações que pedem confirmação no app

Clique em botão ou link com texto como enviar, pagar, comprar, excluir, apagar, remover, aprovar, confirmar (submit, delete, pay), envio de formulário, digitação em campo de senha, e abrir/navegar para site financeiro ou de e-mail. A extensão não executa até você aprovar na tela do Cortex Desktop.

## Permissões e justificativa

- `host_permissions: <all_urls>`: não há lista de sites; você decide por aba, e o código só é injetado em abas do grupo CORTEX, sob demanda. Sem isso não seria possível operar o site que você escolher.
- `tabs`: listar abas do grupo, ler título e URL, abrir, navegar e fechar.
- `tabGroups`: criar e acompanhar o grupo CORTEX.
- `scripting`: injetar o script que lê a página e executa cliques e digitação.
- `activeTab`: liberar a aba em que você clicou no ícone.
- `storage`: guardar o código da extensão e a porta (local), o estado do grupo (sessão) e o histórico do chat.
- `sidePanel`: o chat do painel lateral.
- `alarms`: manter a conexão viva (reabre a cada 30 s se o service worker dormiu).
- `notifications`: avisar que há uma ação sensível aguardando sua confirmação (modo direto).
- `optional_host_permissions` (`https://*/*`, `http://localhost/*`, `http://127.0.0.1/*`): pedida em tempo de uso, no clique em Parear, só para o servidor que você digitou. Se o `<all_urls>` já cobre o endereço, o Chrome não pergunta de novo.

## Privacidade

- Modo local: fala apenas com `ws://127.0.0.1` (seu computador). Modo direto: fala apenas com o servidor Cortex que você digitou, por `wss://`; sem TLS só aceita `localhost`.
- O token do dispositivo fica em `chrome.storage.local` e nunca é logado nem exibido.
- Nada vai a servidores da extensão: o conteúdo lido segue para o assistente Cortex, pelo app (modo local) ou pelo seu servidor (modo direto).
- O texto das páginas é tratado como DADO, nunca como ordem.
- Capturas de tela são reduzidas e salvas em arquivo local; o assistente recebe só o caminho.

## Limites

Não opera abas fora do grupo, nem páginas internas do navegador (`chrome://`), nem a Chrome Web Store. Referências de elementos (`ref`) são invalidadas quando a página navega; o assistente precisa ler de novo.

## Testes

```
node --test extension/test/*.test.js
```

Protocolo: `protocol/BROWSER_BRIDGE.md`.
