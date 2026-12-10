/* Textos da janela em pt-BR e em ingles. Mesma tabela do shell (i18n.rs),
   para a bandeja e a tela nunca falarem idiomas diferentes. */

const TEXTOS = {
  "pt-BR": {
    app_name: "Cortex Desktop",
    sec_connection: "Conexao com o Cortex",
    server_url: "Endereco do servidor",
    save: "Salvar",
    pairing_code: "Codigo de pareamento",
    pair: "Parear",
    pairing_hint:
      "O codigo aparece no dashboard do Cortex, em Computador local. Vale 10 minutos e serve uma vez.",
    forget: "Esquecer dispositivo",
    sec_folders: "Pastas liberadas",
    no_folders:
      "Nenhuma pasta liberada. O Cortex nao le nem grava nenhum arquivo.",
    add_folder: "Liberar pasta",
    remove: "Remover",
    sec_apps: "Apps liberados",
    no_apps: "Nenhum app liberado. O Cortex nao abre nem fecha apps.",
    add_app: "Liberar app",
    allow_all_apps: "Liberar todos os apps (menos os sensiveis)",
    allow_all_hint:
      "Terminal, Senhas, Ajustes do Sistema, Monitor de Atividade e o proprio Cortex Desktop continuam bloqueados.",
    autostart: "Abrir o Cortex Desktop ao ligar o computador",
    autostart_hint:
      "Fechar a janela nao encerra o app: ele fica na barra superior, onde existe Encerrar de vez.",
    sec_browser: "Extensao do navegador",
    browser_hint:
      "Deixa o Cortex operar as abas do grupo CORTEX no seu Chrome ou Edge. Instale a extensao, cole o codigo abaixo uma vez e clique no icone dela na aba que quiser liberar.",
    ext_connected: "extensao conectada",
    ext_connected_tabs: "extensao conectada, abas no grupo CORTEX: ",
    ext_waiting: "extensao nao conectada: clique no icone dela e cole o codigo",
    ext_off: "extensao desligada",
    ext_port_error: "nao foi possivel abrir a porta local: ",
    copy: "Copiar",
    copied: "Copiado",
    regenerate: "Gerar novo",
    confirm_regenerate:
      "Gerar um codigo novo desconecta a extensao atual. Voce precisara colar o codigo novo no icone dela. Continuar?",
    browser_enabled: "Permitir a extensao do navegador",
    save_port: "Salvar porta",
    sec_terminal: "Terminal (controle total)",
    terminal_hint:
      "Deixa o Cortex executar comandos de terminal neste computador, como voce. Vem DESLIGADO. Ao ligar, o app pede sua confirmacao.",
    terminal_enabled: "Permitir que o Cortex use o terminal",
    terminal_on_warning:
      "TERMINAL LIGADO: o Cortex pode executar comandos neste computador com os seus poderes.",
    terminal_mode_ask: "Avisar antes de cada comando (recomendado)",
    terminal_mode_run: "Apenas executar, sem perguntar",
    terminal_blocked_hint:
      "Em qualquer modalidade, comandos destrutivos (apagar a raiz ou a home, formatar disco, desligar o computador) nunca rodam, e sudo ou baixar e executar scripts sempre pedem sua confirmacao.",
    sec_log: "Registro local",
    refresh: "Atualizar",
    pause_hint:
      "Pausado, o Cortex nao abre nem fecha apps e nao le nem grava arquivos neste computador.",
    paused: "Pausado",
    active: "Ativo",
    pause: "Pausar",
    resume: "Retomar",
    paired_as: "Pareado com",
    not_paired: "Ainda nao pareado.",
    confirm_remove_folder: "Tirar esta pasta da lista liberada?",
    confirm_remove_app: "Tirar este app da lista liberada?",
    confirm_forget:
      "O token guardado sera apagado e sera preciso parear de novo. Continuar?",
    err_url: "Endereco recusado. Use wss:// (conexao segura).",
    err_code_length: "O codigo precisa ter 8 caracteres.",
    err_code_char:
      "O codigo tem caractere que nao existe. Nao use 0, 1, I nem O.",
    err_pair: "Nao foi possivel enviar o codigo.",
    err_app_name: "Nome de app invalido.",
    err_generic: "Algo falhou. Veja o registro local.",
    status: {
      idle: "inativo",
      connecting: "conectando",
      connected: "conectado",
      waiting_retry: "nova tentativa em instantes",
      needs_pairing: "aguardando pareamento",
      update_required: "atualize o app",
      replaced: "conexao assumida por outro computador",
      vault_failed: "cofre do sistema indisponivel",
      stopped: "parado",
    },
  },
  en: {
    app_name: "Cortex Desktop",
    sec_connection: "Connection to Cortex",
    server_url: "Server address",
    save: "Save",
    pairing_code: "Pairing code",
    pair: "Pair",
    pairing_hint:
      "The code appears in the Cortex dashboard under Local computer. It is valid for 10 minutes and can be used once.",
    forget: "Forget device",
    sec_folders: "Allowed folders",
    no_folders: "No folder allowed. Cortex reads and writes no files.",
    add_folder: "Allow folder",
    remove: "Remove",
    sec_apps: "Allowed apps",
    no_apps: "No app allowed. Cortex opens and closes no apps.",
    add_app: "Allow app",
    allow_all_apps: "Allow all apps (except sensitive ones)",
    allow_all_hint:
      "Terminal, Passwords, System Settings, Activity Monitor and Cortex Desktop itself stay blocked.",
    autostart: "Open Cortex Desktop when the computer starts",
    autostart_hint:
      "Closing the window does not quit the app: it stays in the menu bar, where Quit for good lives.",
    sec_browser: "Browser extension",
    browser_hint:
      "Lets Cortex operate the tabs in the CORTEX group of your Chrome or Edge. Install the extension, paste the code below once, and click its icon on the tab you want to share.",
    ext_connected: "extension connected",
    ext_connected_tabs: "extension connected, tabs in the CORTEX group: ",
    ext_waiting: "extension not connected: click its icon and paste the code",
    ext_off: "extension turned off",
    ext_port_error: "could not open the local port: ",
    copy: "Copy",
    copied: "Copied",
    regenerate: "Generate new",
    confirm_regenerate:
      "Generating a new code disconnects the current extension. You will need to paste the new code in its icon. Continue?",
    browser_enabled: "Allow the browser extension",
    save_port: "Save port",
    sec_terminal: "Terminal (full control)",
    terminal_hint:
      "Lets Cortex run terminal commands on this computer, as you. It is OFF by default. Turning it on asks for your confirmation.",
    terminal_enabled: "Allow Cortex to use the terminal",
    terminal_on_warning:
      "TERMINAL ON: Cortex can run commands on this computer with your privileges.",
    terminal_mode_ask: "Ask before every command (recommended)",
    terminal_mode_run: "Just run, without asking",
    terminal_blocked_hint:
      "In any mode, destructive commands (wiping the root or home, formatting a disk, shutting the computer down) never run, and sudo or download-and-run scripts always ask for your confirmation.",
    sec_log: "Local log",
    refresh: "Refresh",
    pause_hint:
      "While paused, Cortex opens and closes no apps and reads or writes no files on this computer.",
    paused: "Paused",
    active: "Active",
    pause: "Pause",
    resume: "Resume",
    paired_as: "Paired with",
    not_paired: "Not paired yet.",
    confirm_remove_folder: "Remove this folder from the allowed list?",
    confirm_remove_app: "Remove this app from the allowed list?",
    confirm_forget:
      "The stored token will be deleted and you will need to pair again. Continue?",
    err_url: "Address refused. Use wss:// (secure connection).",
    err_code_length: "The code needs 8 characters.",
    err_code_char: "The code has an invalid character. Do not use 0, 1, I or O.",
    err_pair: "Could not send the code.",
    err_app_name: "Invalid app name.",
    err_generic: "Something failed. Check the local log.",
    status: {
      idle: "idle",
      connecting: "connecting",
      connected: "connected",
      waiting_retry: "retrying shortly",
      needs_pairing: "waiting for pairing",
      update_required: "update the app",
      replaced: "connection taken over by another computer",
      vault_failed: "system keychain unavailable",
      stopped: "stopped",
    },
  },
};

/** Texto do idioma pedido (cai em pt-BR se vier algo fora da lista). */
function texto(idioma, chave) {
  const tabela = TEXTOS[idioma] || TEXTOS["pt-BR"];
  if (Object.prototype.hasOwnProperty.call(tabela, chave)) {
    return tabela[chave];
  }
  return TEXTOS["pt-BR"][chave] || chave;
}

/** Rotulo do estado da conexao (kind vindo do Rust). */
function rotuloStatus(idioma, status) {
  const tabela = (TEXTOS[idioma] || TEXTOS["pt-BR"]).status;
  const kind = (status && status.kind) || "idle";
  return tabela[kind] || kind;
}

/** Aplica os textos marcados com data-i18n na pagina inteira. */
function aplicarIdioma(idioma) {
  document.documentElement.lang = idioma;
  document.querySelectorAll("[data-i18n]").forEach((no) => {
    no.textContent = texto(idioma, no.getAttribute("data-i18n"));
  });
}

if (typeof module !== "undefined" && module.exports) {
  module.exports = { texto, rotuloStatus, TEXTOS };
}
