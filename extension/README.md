# Cortex Navegador (extensão Chrome/Edge)

Permite que o assistente Cortex opere o seu navegador real, já logado, mas SOMENTE nas abas que você liberar. Funciona em conjunto com o Cortex Desktop (ele precisa estar aberto).

## Instalação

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
- `storage`: guardar o código da extensão e a porta (local) e o estado do grupo (sessão).
- `alarms`: manter a conexão viva com o app.

## Privacidade

- Fala apenas com `ws://127.0.0.1` (seu computador). Nada vai a servidores da extensão; o conteúdo lido segue para o assistente Cortex pelo Cortex Desktop.
- O texto das páginas é tratado como DADO, nunca como ordem.
- Capturas de tela são reduzidas e salvas em arquivo local; o assistente recebe só o caminho.

## Limites

Não opera abas fora do grupo, nem páginas internas do navegador (`chrome://`), nem a Chrome Web Store. Referências de elementos (`ref`) são invalidadas quando a página navega; o assistente precisa ler de novo.

## Testes

```
node --test extension/test/logic.test.js
```

Protocolo: `protocol/BROWSER_BRIDGE.md`.
