# Changelog

Todas as mudanças relevantes da **Estação I.A** são documentadas neste arquivo.

O formato segue [Keep a Changelog](https://keepachangelog.com/en/1.1.0/) e o projeto adota [Versionamento Semântico](https://semver.org/spec/v2.0.0.html).

> A Estação I.A é baseada no projeto [ai-memory](https://github.com/akitaonrails/ai-memory), criado por **Fabio Akita** sob a **Licença MIT** (`Copyright (c) 2026 Fabio Akita`), com extensões e camada multi-agentes desenvolvidas por **Gustavo Ribeiro** (`Copyright (c) 2026 Gustavo Ribeiro`), igualmente sob a **Licença MIT**. Veja [`LICENSE`](LICENSE), [`NOTICE`](NOTICE) e [`docs/Estação-ai/Créditos e Licença.md`](docs/Estação-ai/Créditos%20e%20Licença.md).

## [Unreleased]

### Added

- Adicionada Política de Segurança ([`SECURITY.md`](SECURITY.md)) e cabeçalho padronizado com ícone oficial (`docs/logo.png`) e barra de links rápidos no [`README.md`](README.md).

### Changed

- Atualizados [`LICENSE`](LICENSE), [`plugins/codex/LICENSE`](plugins/codex/LICENSE), [`plugins/claude-code/LICENSE`](plugins/claude-code/LICENSE), [`NOTICE`](NOTICE), [`Cargo.toml`](Cargo.toml), [`README.md`](README.md) e [`docs/Estação-ai/Créditos e Licença.md`](docs/Estação-ai/Créditos%20e%20Licença.md) para preservar a licença MIT original de **Fabio Akita** (`Copyright (c) 2026 Fabio Akita`) em conjunto com os direitos autorais de **Gustavo Ribeiro** (`Copyright (c) 2026 Gustavo Ribeiro`).

### Security

- Reforçada validação de navegação same-origin em `crates/ai-memory-web/static/estacao-grafo.js` (bloqueio de URLs protocol-relative `//` e validação explícita antes de `window.location.assign`).
- Limitadas pré-alocações derivadas de entrada do usuário em `crates/ai-memory-web/src/estacao/memoria.rs` (`MAX_PAGINAS_IMPORTACAO = 2000`), `crates/ai-memory-mcp/src/admin.rs`, `crates/ai-memory-core/src/page.rs` e `crates/ai-memory-wiki/src/git.rs`.

## [1.0.2] — 2026-12-04

### Fixed

- Corrigido o script `DEBIAN/postinst` do pacote `.deb` (`scripts/package-deb.sh`) para não usar `pkill -f` amplo em `~/.local/bin` — antes o padrão encerrava processos não relacionados e fechava terminais abertos do usuário (incluindo Hermes e demais ferramentas em `~/.local/bin`). Agora apenas processos do servidor/app/bandeja da própria Estação I.A / `ai-memory` são encerrados via inspeção exata de `/proc/<pid>/exe` e `/proc/<pid>/cmdline`, preservando terminais e pontes `mcp-bridge`/`hook` ativas.
- Melhorada a limpeza de vestígios antigos durante a instalação do `.deb` (binários em `/usr/local`, sobras em `/usr/lib/estacao-ai`, atalhos/autostart e units legadas, sem tocar nos dados em `~/.local/share/estacao-ai`) e garantida a reinicialização automática do serviço já na nova versão (`systemctl --user enable` + `restart`, com fallback em segundo plano).
- Adicionado o campo `version` em `/healthz` e detecção automática de versão no lançador `estacao-ai app`, reiniciando ou substituindo com segurança servidores locais antigos para impedir conflitos e evitar que versões antigas continuem ativas após atualização.

## [1.0.1] — 2026-12-04

### Fixed

- Corrigido overflow responsivo em larguras móveis (`320px`) nas abas de projeto do painel web (`.project-tabs` em 2 colunas com quebra de linha controlada mantendo alvo mínimo de `44px`). (#33)
- Corrigido transbordamento de textos, códigos inline, blocos `<pre>`, pills, cartões e cabeçalhos na interface da Estação I.A para permanecerem dentro dos limites delimitados da tela. (#33)
- Corrigida a permanência do ícone antigo após upgrade para a linha 1.0.x no Linux: `ensure_tray_icon_png` agora substitui `data_dir/estacao-ai.png` quando desatualizado e sincroniza cópia legada em `~/.local/share/icons/hicolor/256x256/apps/estacao-ai.png`. (#33)
- Alinhadas referências residuais de versões antigas nos workflows, testes de atualização e templates de empacotamento para a série oficial `1.0.x`. (#32)

## [1.0.0] — 2026-12-03

### Added

- Lançamento oficial da Estação I.A com dez modelos de robôs e telas faciais que expressam emoções, fala, processamento e repouso. O operador pode escolher suas reações e compartilhá-las nas salas Nostr.

### Changed

- Novo ícone de trem no painel e no aplicativo desktop.
- Projetos concentram o desenvolvimento, o multi-terminal e a memória. O Chalé 3D fica disponível nos chats.
- O histórico de desenvolvimento passa de 1.x para 0.x (por exemplo, 1.8.13 corresponde a 0.8.13). O registro original das publicações está em [Histórico de desenvolvimento original](docs/changelog/estacao-desenvolvimento-original.md).
- Instalações anteriores numeradas como 1.x precisam instalar a 1.0.0 manualmente para seguir a sequência oficial de atualizações.

### Removed

- TV, reprodução e busca de vídeos do YouTube no ambiente 3D.


## [0.8.13] — 2026-12-03

### Fixed

- Corrigido o erro 403 ao listar terminais e conectar o stream PTY: ambas as requisições passaram a enviar o cabeçalho da interface exigido pelo servidor, preservando as verificações de origem e administrador. (#24)
- Separados os destinos de execução de projetos e Chat, impedindo o envio entre os dois grupos. (#24)

### Changed

- Concentrado o multi-terminal na aba de cada projeto; a rota global `/terminal` passou a redirecionar para Projetos. (#24)
- Separados os cadastros e seletores de LLMs CLI diretas e agentes de Chat, com ajustes na apresentação dos avatares e do grafo. (#24)

## [0.8.12] — 2026-12-03

### Fixed

- **Compilação Windows restaurada e truncamento UTF-8 seguro no atualizador** ([`atualizacao.rs`](crates/ai-memory-web/src/estacao/atualizacao.rs)):
  - Corrigidos os imports de `std::path::{Path, PathBuf}` que estavam restritos a `unix`/`linux` e quebravam o build MSVC (`windows-installer.yml` e `windows cross-build`).
  - Restrito `substituir_binario_atomico` a `target_os = "linux"` para evitar alerta `dead_code` em macOS sob `-D warnings`.
  - Corrigido o truncamento de notas de release em `montar_info` para respeitar limites de caracteres UTF-8 (`chars().take(1200)`) sem risco de pânico em textos em português.
- **Migração segura de hooks/MCP e desinstalação limpa sem quebrar agentes de IA** ([`package-deb.sh`](scripts/package-deb.sh), [`installer.iss`](packaging/windows/installer.iss), [`app.rs`](crates/ai-memory-cli/src/commands/app.rs)):
  - `.deb` `DEBIAN/postinst`: antes de remover binários sombra em `~/.local/bin`, `~/.local/lib/estacao-ai`, `~/.cargo/bin` e `~/bin`, migra automaticamente todas as referências em arquivos de hooks/MCP (Antigravity, Codex, Claude Code, Gemini, Cursor, Qwen, Factory Droid, CodeBuddy, Grok, OpenCode) para `/usr/bin/estacao-ai` e `/usr/lib/estacao-ai/`, eliminando falhas `exit status 127` nos agentes.
  - `.deb` `DEBIAN/postinst`: restringido o filtro de `pkill` e da unidade systemd apenas a caminhos em espaço de usuário (nunca afetando `/usr/bin/estacao-ai`).
  - `.deb` `DEBIAN/prerm` e Windows `[UninstallRun]`: ao desinstalar o pacote (sem afetar upgrades), executa `estacao-ai uninstall --apply --yes` para remover hooks, MCP, skills e serviço de usuário sem deixar hooks órfãos e preservando os dados do usuário.
  - `estacao-ai app`: `.auto-setup-v1` agora registra o caminho canônico do executável instalado e refaz a sincronização idempotente (`setup --yes`) caso o executável mude de local.
- **Estabilidade do teste E2E de mutação do painel web** ([`web_dashboard_browser.mjs`](tests/e2e/web_dashboard_browser.mjs)):
  - Ampliado de 12s para 25s o tempo de espera inicial pelos relatórios de hook na inicialização do servidor debug em CI.

## [0.8.11] — 2026-12-03

### Fixed

- **Remoção automática de versões antigas ao instalar ou atualizar** ([`package-deb.sh`](scripts/package-deb.sh), [`instalar-atalho.sh`](packaging/desktop/instalar-atalho.sh), [`installer.iss`](packaging/windows/installer.iss), [`atualizacao.rs`](crates/ai-memory-web/src/estacao/atualizacao.rs), [`app.rs`](crates/ai-memory-cli/src/commands/app.rs), [`upgrade.rs`](crates/ai-memory-cli/src/commands/upgrade.rs)):
  - `.deb`: `DEBIAN/control` agora declara `Conflicts`/`Replaces: ai-memory` e o `postinst` encerra processos em espaço de usuário, remove cópias sombra antigas em `~/.local/bin`, `~/.cargo/bin`, `~/bin` e `~/.local/lib/estacao-ai` (sem tocar em `~/.local/share/estacao-ai`) e atualiza atalhos no desktop.
  - Windows (`installer.iss` e `ensure_windows_self_install`): adiciona `[InstallDelete]`, encerra processos `estacao-ai`/`ai-memory`/`estacao-ai-desktop`, executa desinstaladores silenciosos de instalações legadas ou em outra pasta, limpa sobras `.old`/`.anterior-*`/`estacao-update-*.exe` e atualiza os atalhos sem bloquear na marca `.shortcuts-v1`.
  - Atualizador in-app e `estacao-ai upgrade` / `app`: preservam symlinks de `~/.local/bin/estacao-ai` sem duplicar binário e varrem resíduos `.anterior-*`, `.old`, `.new`, `(deleted)` e pacotes `.deb` antigos mantendo apenas os dados do usuário.

## [0.8.10] — 2026-12-03

### Added

- **Multi-Terminal PTY real completo e multi-instância** ([`terminal.rs`](crates/ai-memory-web/src/estacao/terminal.rs), [`estado.rs`](crates/ai-memory-web/src/estacao/estado.rs), [`routes/mod.rs`](crates/ai-memory-web/src/routes/mod.rs), [`statics.rs`](crates/ai-memory-web/src/routes/statics.rs), [`estacao.js`](crates/ai-memory-web/static/estacao.js), [`estacao.css`](crates/ai-memory-web/static/estacao.css), [`base.html`](crates/ai-memory-web/templates/base.html)):
  - Novo backend PTY persistente com `portable-pty` suportando até 16 sessões interativas simultâneas, stream SSE em tempo real (`init`/`out`/`exit`), `scrollback` de `256 KiB` por sessão e redimensionamento automático do PTY.
  - Emulador `xterm.js` (`6.0.0`) + `FitAddon` (`0.11.0`) embutido no binário, com suporte a múltiplas abas, layouts **1x**, **2x** (dividido) e **4x** (grade até 4 terminais simultâneos), renomeação, `Ctrl+C`, zoom de fonte e nova tela dedicada **`>_ Terminal`** (`/terminal`) acessível pelo menu lateral e pelos projetos.

### Changed

- **Separação completa entre LLMs e Agentes na hierarquia e no Grafo** ([`graph.rs`](crates/ai-memory-web/src/routes/graph.rs), [`graph.html`](crates/ai-memory-web/templates/graph.html), [`estacao-grafo.js`](crates/ai-memory-web/static/estacao-grafo.js), [`estacao.js`](crates/ai-memory-web/static/estacao.js)):
  - No Grafo de Conhecimento, CLIs/modelos diretos e harnesses da máquina (`Claude Code`, `Codex`, `Antigravity CLI`, `Gemini CLI`, etc.) aparecem como **`LLM`** (`#eab308`) separados de **`Agente`** (`#10b981`), posicionados acima dos Agentes tanto em **`⊞ Clusters`** quanto na cadeia **`⫶ Hierarquia`** (`LLMs → Agentes → Projetos & Memórias → Conhecimento durável → Sessões & Atividade`).
  - Em toda a interface (`LLMs & Agentes` em `/modelos`, seletores de projeto/chat, barra `⚡ LLMs CLI`, cockpit, selects de tarefas e `Consumo e uso`), **LLMs** aparecem separadas e acima dos **Agentes** especializados.

## [0.8.9] — 2026-12-03

### Added

- **Modo LLMs CLI direto em Projetos (alternável com Modo Agentes)** ([`estado.rs`](crates/ai-memory-web/src/estacao/estado.rs), [`http.rs`](crates/ai-memory-web/src/estacao/http.rs), [`execucao.rs`](crates/ai-memory-web/src/estacao/execucao.rs), [`estacao.js`](crates/ai-memory-web/static/estacao.js), [`estacao.css`](crates/ai-memory-web/static/estacao.css), [`testes.rs`](crates/ai-memory-web/src/estacao/testes.rs)):
  - Novo alternador **🤖 Agentes / ⚡ LLMs CLI** no topo do projeto e no modal de configuração (`modo_llm_direto`).
  - No modo **LLMs CLI direto**, é possível usar Codex, Claude, Gemini, Ollama e demais CLIs diretamente no mesmo chat e na mesma pasta do projeto sem fracionar em agentes/papéis/tarefas, escolhendo a LLM ativa pela barra acima do campo de mensagem (ou via `@Nome`) mantendo memória automática (`ai-memory`) e regras no Grafo.

## [0.8.8] — 2026-12-03

### Changed

- **Novo visual Obsidian Glass (Ciano / Violeta / Esmeralda)** ([`base.html`](crates/ai-memory-web/templates/base.html), [`estacao.css`](crates/ai-memory-web/static/estacao.css), [`graph.html`](crates/ai-memory-web/templates/graph.html)):
  - Paleta escura Obsidian (`#0b0c10` / `#13151d`) com acentos luminosos em ciano (`#38bdf8`), violeta (`#8b5cf6`) e esmeralda (`#10b981`), sidebar com indicador luminoso no item ativo, badge de versão em pill ciano, topbar em vidro fosco e botões primários com gradiente ciano→índigo.
  - Avatares dos agentes com gradientes modernos, balões de chat refinados, barras de consumo de tokens em gradiente, Multi-Terminal obsidian (`#080a0f`) e Grafo de Conhecimento com canvas radial luminoso e legenda destacando **Regras** (`#f43f5e`).
  - Removida definição duplicada de `.est-update-banner` em `estacao.css` (centralizada em `base.html`).

## [0.8.7] — 2026-12-03

### Added

- **Memória automática de pasta de projeto e promoção de Regras no Grafo** ([`memoria.rs`](crates/ai-memory-web/src/estacao/memoria.rs), [`execucao.rs`](crates/ai-memory-web/src/estacao/execucao.rs), [`testes.rs`](crates/ai-memory-web/src/estacao/testes.rs)):
  - Sempre que uma LLM executa em uma pasta de projeto (não-chat), a Estação I.A vincula automaticamente o escopo de memória ao projeto e grava o registro completo da interação em `sessions/estacao-<id>.md` no `ai-memory`.
  - Prompts de projeto passaram a instruir as LLMs a registrar regras específicas via `memory_write_page` (`_rules/<slug>.md`) e/ou `REGRA_PROJETO: <Título> | <Descrição>`, promovendo automaticamente cada regra identificada para `_rules/<slug>.md` (`tier: procedural`, `pinned: true`) como nó **Regra** no Grafo de Conhecimento.

### Fixed

- **Erro HTTP 403 ao aplicar atualizações pela barra global** ([`base.html`](crates/ai-memory-web/templates/base.html), [`atualizacao.rs`](crates/ai-memory-web/src/estacao/atualizacao.rs)):
  - Incluído o cabeçalho obrigatório `X-Estacao-UI: 1` nas requisições de atualização em `base.html`, preservando mensagens de erro em texto puro do servidor.
  - Adicionado suporte opcional a `GITHUB_TOKEN`/`GH_TOKEN` na consulta de releases do GitHub e mensagem amigável quando a API retornar HTTP 403 por limite de requisições.

## [0.8.6] — 2026-12-03

### Fixed

- **Detecção resiliente de CLIs (`codex`, `claude`, etc.) com `PATH` contendo aspas e Codex standalone** ([`processo.rs`](crates/ai-memory-web/src/estacao/processo.rs)):
  - `localizar_binario()` agora consulta diretamente `caminho_busca_lista()` em vez de depender de `std::env::join_paths(...).unwrap_or_default()`, impedindo que uma entrada malformada no `PATH` herdado do Windows zere toda a busca e marque CLIs instaladas como **CLI ausente**.
  - `caminho_busca()` filtra apenas entradas inválidas individualmente e inclui também a varredura automática de `~/.codex/packages/standalone/releases/*/bin`.

## [0.8.5] — 2026-12-02

### Fixed

- **Detecção do Codex CLI e catálogo de modelos** ([`processo.rs`](crates/ai-memory-web/src/estacao/processo.rs), [`catalogo.rs`](crates/ai-memory-web/src/estacao/catalogo.rs), [`testes.rs`](crates/ai-memory-web/src/estacao/testes.rs)):
  - Priorizadas extensões nativas no Windows (`.exe`, `.cmd`, `.bat`) antes de arquivos sem extensão em `localizar_binario`, evitando selecionar o shim POSIX `#!/bin/sh` gerado pelo `npm`.
  - Ampliado `caminho_busca()` para descobrir automaticamente instalações via **NVM** (`~/.nvm/versions/node/*/bin`), **FNM**, `pnpm`, `yarn`, `asdf`, `mise`, `~/.codex/bin`, `/usr/local/bin`, Homebrew e `NVM_HOME`/`Programs\nodejs`/`pnpm` no Windows.
  - Reduzido o timeout de sondagem no catálogo para `6s` com `CREATE_NO_WINDOW` no Windows e adicionado fallback para `models_cache.codex_work_desktop.json` em `modelos_codex()`.

## [0.8.4] — 2026-12-02

### Added & Changed

- **Versionamento dinâmico global na barra lateral** ([`base.html`](crates/ai-memory-web/templates/base.html)): exibe sempre a versão instalada (`v{{ crate::templates::VERSION }}`, lida de `CARGO_PKG_VERSION`, sem valores fixos) acompanhada do botão **↻ Atualizações** em todas as telas autenticadas, mantendo páginas públicas de login sem exposição de versão ([`login.html`](crates/ai-memory-web/templates/login.html), [`change_password.html`](crates/ai-memory-web/templates/change_password.html)).
- **Banner global de atualizações em todas as abas** ([`base.html`](crates/ai-memory-web/templates/base.html), [`estacao.js`](crates/ai-memory-web/static/estacao.js)): centralizado o fluxo de verificação e aplicação de atualizações em `window.EstacaoUpdate` com CSS próprio para temas claro/escuro, passando a aparecer em Chats, Projetos, Modelos, Consumo, Memória dos projetos, Grafo de conhecimento, Revisão de aprendizado, Saúde do servidor e Documentação (removendo duplicidade de `estacao.js`).

## [0.8.3] — 2026-12-02

### Changed

- **Grafo de conhecimento estruturado em clusters por projeto e sem poluição visual** ([`graph.rs`](crates/ai-memory-web/src/routes/graph.rs), [`learnings.rs`](crates/ai-memory-web/src/routes/learnings.rs), [`templates.rs`](crates/ai-memory-web/src/templates.rs), [`graph.html`](crates/ai-memory-web/templates/graph.html), [`estacao-grafo.js`](crates/ai-memory-web/static/estacao-grafo.js)):
  - **Agrupamento por projeto (`data-group`)** com 3 modos de visualização (`⊞ Clusters`, `◎ Neural` e `⫶ Hierarquia`), separando cada projeto em uma ilha com halo e título próprio e mantendo `Agente`s compartilhados em ponte superior.
  - **Filtro inteligente `✦ Essencial` vs `◈ Mostrar tudo`**: oculta categorias efêmeras (`Prompt`, `Sessão`, `Atividade`, `Handoff`) por padrão em grafos densos, exibe contadores por categoria e adiciona seletor rápido de projeto/grupo + botão para isolar um grupo no inspetor.
  - **Curadoria no backend e cores distintas**: filtra escopos temporários vazios (`scratch*`, `tmp*`, `teste*`, `images`), reduz ruído de handoffs/prompts repetitivos por escopo e elimina cores duplicadas entre categorias.
  - **Anti-colisão rótulo↔nó (`boxHitsCircle`)**: evita que rótulos cubram nós vizinhos ao escolher a melhor posição entre 4 candidatos.

### Fixed & Security

- **Segurança (`companions/estacao-ai-ts` e `companions/estacao-ai-desktop`)**: atualizado o override de `minimatch` para `^11.0.8` (zerando os alertas Dependabot #8/#10 e restaurando o CI verde em `npm audit`) e atualizado `cookie` (`0.18.2 → 0.18.3`, alerta #9).
- **Otimização e confiabilidade na Estação**: pausado o loop 3D (`requestAnimationFrame`) quando a aba do navegador está oculta ([`estacao-3d.js`](crates/ai-memory-web/static/estacao-3d.js)), deduplicada a verificação de `cli_encontrada` no polling `/estacao/api/estado` ([`http.rs`](crates/ai-memory-web/src/estacao/http.rs)) e adotado nome temporário único para o instalador no auto-update Windows ([`atualizacao.rs`](crates/ai-memory-web/src/estacao/atualizacao.rs)).

## [0.8.2] — 2026-12-02

### Changed

- **Restauração da arquitetura com Agentes em Projetos e Chat (remoção do núcleo `.lua`)** ([`estado.rs`](crates/ai-memory-web/src/estacao/estado.rs), [`http.rs`](crates/ai-memory-web/src/estacao/http.rs), [`execucao.rs`](crates/ai-memory-web/src/estacao/execucao.rs), [`estacao.js`](crates/ai-memory-web/static/estacao.js), [`README.md`](README.md)): removidos o núcleo autônomo `.lua` (`mlua`, `kernel.lua`, `kernel_lua.rs`, `kernel_autonomo.rs`, `llm_geral.rs`, `unificacao.rs`) e as rotas `/estacao/api/kernel*`, restaurando o fluxo completo com **Pensador**, equipe de agentes especialistas e delegação de tarefas em **Projetos**, além da aba **Modelos de IA** para Projetos e Chat.

### Fixed

- **Diálogo sequencial entre agentes no chat** ([`execucao.rs`](crates/ai-memory-web/src/estacao/execucao.rs)): mantido o enfileiramento sequencial para que cada agente enxergue a fala anterior antes de responder.
- **Modal de importar/inspecionar memória e responsividade de menus** ([`estacao-memoria.js`](crates/ai-memory-web/static/estacao-memoria.js), [`tailwind.config.js`](crates/ai-memory-web/tailwind.config.js), [`base.html`](crates/ai-memory-web/templates/base.html), [`input.css`](crates/ai-memory-web/static/input.css), [`estacao.css`](crates/ai-memory-web/static/estacao.css), [`estacao.js`](crates/ai-memory-web/static/estacao.js)): mantidos o rodapé fixo do modal de importação, classes Tailwind completas e fechamento automático do popover de ações.
- **Aplicação automática de atualizações no Linux** ([`atualizacao.rs`](crates/ai-memory-web/src/estacao/atualizacao.rs), [`package-deb.sh`](scripts/package-deb.sh)): mantida a atualização de `~/.local/lib/estacao-ai/estacao-ai`, reinício via `systemd-run` com shutdown cooperativo, correção do parser `extrair_exec_start_path` e `Exec=/usr/bin/estacao-ai app` no `.deb`.

## [0.8.1] — 2026-11-30

### Changed

- **Núcleo `.lua` + LLM dedicada por projeto (sem agentes em Projetos)** ([`estado.rs`](crates/ai-memory-web/src/estacao/estado.rs), [`llm_geral.rs`](crates/ai-memory-web/src/estacao/llm_geral.rs), [`kernel_lua.rs`](crates/ai-memory-web/src/estacao/kernel_lua.rs), [`kernel.lua`](crates/ai-memory-web/src/estacao/lua/kernel.lua), [`kernel_autonomo.rs`](crates/ai-memory-web/src/estacao/kernel_autonomo.rs), [`execucao.rs`](crates/ai-memory-web/src/estacao/execucao.rs), [`estacao.js`](crates/ai-memory-web/static/estacao.js)): cada projeto agora possui seu próprio `kernel.lua` isolado (`projetos/<id>/kernel.lua`), seleção e auto-substituição independente de LLM, orçamento de tokens próprio e memória da 1ª mensagem enviada (`objetivo_inicial`), interagindo diretamente com o usuário (incluindo pedidos de confirmação quando aplicável) e agindo de forma autônoma sobre a pasta e tarefas do projeto sem designação de agentes (agentes permanecem apenas na aba **Chat**).

### Fixed

- **Detecção das LLMs autenticadas no painel do Núcleo `.lua`** ([`estacao.js`](crates/ai-memory-web/static/estacao.js)): decodificada corretamente a resposta JSON (`r.json()`) e incluídos os cabeçalhos CSRF/sessão em `/estacao/api/kernel`, `/estacao/api/kernel/config` e `/estacao/api/kernel/executar`, exibindo imediatamente todos os provedores e CLIs autenticados detectados na máquina.
- **Aplicação automática de atualizações no Linux** ([`atualizacao.rs`](crates/ai-memory-web/src/estacao/atualizacao.rs), [`package-deb.sh`](scripts/package-deb.sh)): `aplicar_deb_linux` agora atualiza também `~/.local/lib/estacao-ai/estacao-ai` além de `~/.local/bin/estacao-ai`, verifica se `estacao-ai.service` está ativo para o mesmo executável (ou agenda `app --no-open` direto pelo novo binário quando roda em modo standalone) e solicita o desligamento cooperativo (`request_shutdown()`); o `.deb` também fixa `/usr/bin/estacao-ai app` no atalho de desktop para evitar conflito com binários antigos em `~/.local/bin`.

## [0.8.0] — 2026-11-30

### Added

- **Núcleo autônomo em Lua 5.4 (`kernel.lua` + `mlua` vendored)** ([`kernel_lua.rs`](crates/ai-memory-web/src/estacao/kernel_lua.rs), [`kernel.lua`](crates/ai-memory-web/src/estacao/lua/kernel.lua)): VM Lua isolada com APIs tipadas (`estacao.*`), agendador periódico, rotas `/estacao/api/kernel*` e painel **"Núcleo Autônomo (.lua) & LLM Geral"** para inspecionar/customizar o script, controlar orçamento de tokens e executar ciclos autônomos sem delegação manual.
- **LLM Geral mais capaz com auto-substituição** ([`llm_geral.rs`](crates/ai-memory-web/src/estacao/llm_geral.rs)): ranqueia provedores API e CLIs locais autenticadas, acompanha taxa de erro, qualidade de mesclagem e orçamento diário/por ciclo, e promove automaticamente outro candidato quando o modelo atual falha ou fica atrás em desempenho.
- **Unificação física de projetos e otimização autônoma** ([`unificacao.rs`](crates/ai-memory-web/src/estacao/unificacao.rs), [`kernel_autonomo.rs`](crates/ai-memory-web/src/estacao/kernel_autonomo.rs)): consolida múltiplos chats/projetos sobre o mesmo assunto sob nome e escopo canônicos (Estação + Wiki/SQLite via `Wiki::merge_project`), detecta repetições em código/uso/conversas, otimiza diretamente na pasta do projeto e publica relatório + aprendizados.
- **Grafo de conhecimento orientado a aprendizados por projeto** ([`graph.rs`](crates/ai-memory-web/src/routes/graph.rs), [`estacao-grafo.js`](crates/ai-memory-web/static/estacao-grafo.js)): conecta projetos unificados aos relatórios de unificação/otimização e nós de aprendizado, destacando **"O que está sendo aprendido"** no inspetor lateral.

### Fixed

- **Diálogo sequencial entre agentes no chat** ([`execucao.rs`](crates/ai-memory-web/src/estacao/execucao.rs)): turnos enfileirados em sequência para que cada agente monte seu raciocínio somente após o anterior terminar e já enxergue a última fala e contexto atualizado.
- **Modal de importar/inspecionar memória e responsividade de menus** ([`estacao-memoria.js`](crates/ai-memory-web/static/estacao-memoria.js), [`tailwind.config.js`](crates/ai-memory-web/tailwind.config.js), [`base.html`](crates/ai-memory-web/templates/base.html), [`input.css`](crates/ai-memory-web/static/input.css), [`estacao.css`](crates/ai-memory-web/static/estacao.css), [`estacao.js`](crates/ai-memory-web/static/estacao.js)): rodapé fixo com corpo rolável no modal sem exigir redução de zoom, classes Tailwind completas, remoção do botão `☰ Menu` duplicado e ajuste do grid para janelas de `1120px+`.

## [0.7.8] — 2026-11-29

### Changed

- A Estação I.A voltou a abrir diretamente em uma **guia normal do navegador padrão** (Google Chrome, Edge, Firefox, etc.) ao clicar no atalho ou ao concluir o instalador (`estacao-ai app`), removendo o modo janela/aplicativo isolado (`--app` / GTK3 / Tauri) e o monitor de bandeja que interceptava e minimizava janelas do navegador.
- Atualizado o instalador Windows (`installer.iss`) e o atalho Linux (`.desktop`) para abrir diretamente no navegador padrão, mantendo o servidor local (`127.0.0.1:49374`) silencioso em segundo plano.

## [0.7.7] — 2026-11-27

### Fixed

- Corrigida a abertura do aplicativo no Linux para abrir em **janela desktop nativa própria (GTK3 + WebKit2 4.1)** com ícone da Estação I.A, sessão Nostr de 30 dias persistida, download de backups em `Downloads`, links externos redirecionados ao navegador e minimização direta para a área de notificação ao minimizar ou fechar a janela (sem abrir o navegador Google Chrome).
- Corrigida a exibição inicial (modo normal) do **Grafo de conhecimento** ([`estacao-grafo.js`](crates/ai-memory-web/static/estacao-grafo.js)): removido o feedback loop de `ResizeObserver` causado por dimensionamento inline em pixels no `<canvas>` que zerava e apagava o canvas a cada quadro até clicar em **Expandir grafo**.
- Ampliados o **Grafo de conhecimento** (`/web/graph` e `/web/w/:ws/:proj/graph`), a **Revisão de aprendizado** (`/web/pending`) e a **Estante de Conhecimento 3D** (`/estacao/api/estante`) para consolidar e exibir tudo o que foi aprendido por cada projeto na máquina (regras, decisões, alertas, sessões, handoffs, agentes externos como Claude Code, Codex e Antigravity CLI, e sinais capturados por hooks), inclusive em projetos que rodam fora da Estação I.A ou ainda sem consolidação LLM ([`learnings.rs`](crates/ai-memory-web/src/routes/learnings.rs)).
- Alinhado o `--class=EstacaoAI` no fallback Chromium com o `StartupWMClass=EstacaoAI` do atalho `.desktop` e adicionadas dependências recomendadas no pacote `.deb`.

## [0.7.6] — 2026-11-27

### Added

- Novo visualizador neural interativo estilo Obsidian para o **Grafo de conhecimento** ([`estacao-grafo.js`](crates/ai-memory-web/static/estacao-grafo.js)), com simulação force-directed amortecida, brilho neural por conexões, destaque de vizinhança no foco, rótulos anti-colisão legíveis, zoom/pan, busca instantânea, filtros por categoria, painel inspetor lateral de conexões, ajustes de física em tempo real e modo **Expandir grafo** em tela cheia.
- Adicionado suporte à bandeja do sistema (área de tarefas) no Linux (`AyatanaAppIndicator3` / `Gtk.StatusIcon`) além do Windows em [`windows_tray.rs`](crates/ai-memory-cli/src/commands/windows_tray.rs), com subcomando residente `tray`.

### Changed

- Ao minimizar ou executar o aplicativo já rodando (`estacao-ai app`), a janela é minimizada para a área de notificação/bandeja da barra de tarefas (evitando janelas duplicadas), e o menu de contexto (botão direito) no ícone permite **Abrir Estação I.A**, **Minimizar para a área de tarefas** e **Fechar Estação I.A de vez**.
- Classificação cromática automática por categoria de memória (`Regra`, `Decisão`, `Alerta`, `Conceito`, `Sessão`, `Nota`) e metadados `data-*` no grafo SSR ([`graph.rs`](crates/ai-memory-web/src/routes/graph.rs)).

## [0.7.5] — 2026-11-27

### Changed

- Movida a central de exportação, inspeção e importação de memória da aba **Projetos** para **Grafo de conhecimento** e **Revisão de aprendizado** (`/web/graph` e `/web/pending`), via componente dedicado [`estacao-memoria.js`](crates/ai-memory-web/static/estacao-memoria.js), com resumo detalhado (`/estacao/api/memorias/resumo`), exportação completa em 1 clique (`{"tudo": true}` incluindo entidades, relações do grafo, revisões de aprendizado pendentes e aprendizados da Estação), importação em lotes acima de 8 MiB e limite HTTP ampliado para 128 MiB.

### Fixed

- Corrigido o rastreamento de alterações no modal **Conta Nostr & Contatos** (`abrirModalNostr`) e no contexto de projeto para não exibir `"Descartar alterações?"` após salvar o perfil ou conectar um contato `npub`.
- Eliminados recarregamentos indesejados da página (`location.reload()`) ao perder sessão em abas abertas, em atualizações do cofre em outra aba via `storage`, durante abertura de modais em `carregar()` e em abas ocultas (`document.hidden`), além de estabilizar a ordenação de `presenca_salas` e `memorias` em `/estacao/api/estado`.
- Validado o `frontmatter` antes de purgar o escopo no modo `substituir` da importação de memórias, evitando perda de dados em pacotes inválidos.

## [0.7.4] — 2026-11-26

### Fixed

- Corrigida a persistência do login Nostr por 30 dias, com expiração explícita do cookie, restauração pelo dispositivo e vínculo local de uso único sem renovar o prazo original.
- Adicionado o controle do serviço em segundo plano pela bandeja do Windows, com opções de abrir e encerrar o aplicativo.
- Corrigida a atualização no Windows para encerrar o supervisor e o servidor antes da troca dos arquivos; removido o encerramento indiscriminado de processos pelo nome no instalador.
- Removido o corte de 10.000 páginas na exportação de conhecimento e utilizada a gravação em lote por projeto na importação. Verificada a reconstrução de entidades e relações entre projetos em uma base vazia.
- Corrigida a compilação em Linux/CI com `-D warnings` ao expor `WebState::request_shutdown` na API de encerramento.
- Removida a seção de histórico de versões do `README.md` (mantendo o histórico completo em `CHANGELOG.md`) e atualizados os links e documentos da Estação para a versão `1.7.4`.

## [0.7.3] — 2026-11-25

### Added

- **Gestão completa de Memória dos Projetos (`/web/projetos`)**: adicionados endpoints protegidos (`GET /estacao/api/memorias/inspecionar`, `POST /estacao/api/memorias/exportar`, `POST /estacao/api/memorias/importar` com limite de 16 MiB e `Acao::ExcluirMemoria`) e interface completa com seleção total ou individual, exportação em pacote portátil `estacao-ai-memoria-v1` (`.json`), importação seletiva com pré-visualização por projeto (modos **Mesclar** e **Substituir**), inspeção detalhada de páginas e sessões e exclusão individual com proteção da memória global (`default/_global`).
- **Documentação ampliada no `README.md`**: nova seção **Novas versões** logo no início do README e guia detalhado explicando para que serve e como utilizar todas as funções da Estação I.A (incluindo Memória dos Projetos, Chats/Chalé 3D, Projetos 2D, Modelos de IA, Consumo e Nostr).

### Fixed

- **Detecção do Codex CLI e ferramentas no Windows**: ampliado o `caminho_busca()` em `estacao/processo.rs` para incluir `USERPROFILE`/`LOCALAPPDATA`/`APPDATA`/`ProgramFiles`, `WindowsApps` (aliases MSIX com reparse point) e `CODEX_HOME` no catálogo e painel de consumo; corrigida a resolução de `codex` e normalização `\\?\` em `codex_hook_trust` (`doctor`/`setup`), e evitado que falhas transitórias em `carregarCatalogo()` deixem a lista de ferramentas presa em `[]`.

## [0.7.2] — 2026-11-25

### Security

- **Dependências (`libz-sys 1.1.33`, `url 2.5.9`, `rustix 1.1.6`)**: atualizados os lockfiles do workspace e dos companions para encerrar `RUSTSEC-2026-0544` (`libz-sys`), `RUSTSEC-2026-0592` (`url`) e `RUSTSEC-2026-0486` (`rustix`).

### Fixed

- **Smart TV 3D (YouTube)**: alinhada a leitura da busca no Chalé 3D ao formato `{ results, title, channel, duration }` retornado por `/estacao/api/youtube`.
- **Abertura em modo aplicativo no Windows (`estacao-ai app` / `iniciar.ps1`)**: corrigida a descoberta do Edge/Chrome/Brave nos diretórios padrão de instalação do Windows (`ProgramFiles`, `ProgramFiles(x86)`, `LOCALAPPDATA` e `Last Browser` em `desktop-app-profile`) para abrir janela isolada `--app=` mesmo fora do `PATH`, com inicialização em segundo plano via `service-host` sem deixar console aberto, e atualizado o `iniciar.ps1` para chamar `estacao-ai app`.
- **Primeiro carregamento sem CLI & Statusline multiplataforma**: corrigido travamento em `"Carregando…"` quando `auto_configurar` encontra zero ferramentas ativas, removido caminho pessoal fixo da aba Consumo e adicionado `scripts/estacao/statusline-limites.ps1` para Windows.
- **Orquestração, parser de avaliações e instalador Windows**: corrigida colisão de prefixo em menções `@Nome`, parsing balanceado de `AVALIACAO_JSON:` ignorando colchetes posteriores e fechamento seguro de `estacao-ai.exe` via `CloseApplications` no Inno Setup.
- **CI, companions, plugins, CodeQL e Nix**: corrigidos erros de `clippy`/`rustfmt`, imports `estacao_ai_*` nos companions, `Cargo.lock` do `estacao-ai-desktop`, manifests e testes E2E de `plugins/` e relay (`--estacao-ai-bin` e versão `1.7.2`), asserções `pt-BR` do console de gerenciamento em `ai-memory-mcp`, `upload-sarif` v4.39.4 no CodeQL, `flake.nix` sem hash órfão de `zip-8.6.0` e `scripts/check-dashboard-core-mutations.py`.

### Changed

- **Design System e acessibilidade**: *focus trap* e confirmação segura em modais/diálogos, barra indeterminada quando provedor não informa `%` livre, cores completas por provedor em `.dc-msg-name` e renderização de Markdown no feed e diálogo do Chalé 3D.

## [0.7.1] — 2026-11-25

### Security

- **Dependências (`zip 9.8.2` + `candle 0.11.1`)**: atualizada toda a árvore do workspace para `zip 9.8.2`, encerrando os 5 CVEs do `zip 8.6` (incluindo o crítico `CVE-2026-115905`).
- **Blindagem de salas compartilhadas Nostr (`SincronizarSalaCompartilhada`)**: comandos shell vindos de payloads remotos são sempre ignorados (`echo '(agente remoto Nostr)'`), `pasta`/`memoria` externos são zerados, agentes do operador local nunca são sobrescritos e `testar_agente` recusa executar agentes remotos.
- **Hardening do auto-atualizador**: `POST /estacao/api/atualizacao/aplicar` agora exige cabeçalho CSRF (`x-estacao-ui: 1`), validação `Origin == Host`, permissão de administrador, verificação **obrigatória** (*fail-closed*) de `SHA256SUMS.txt` e sanitização estrita de nome de arquivo contra *path traversal*.
- **Limites na busca do YouTube**: aplicados teto de 200 caracteres na query e limite de 4 MiB na leitura do HTML de resposta.

### Fixed

- **Hibernação (`zzz`) de agentes em chats e projetos compartilhados**: corrigido o cálculo de presença (backend e frontend) para que os agentes pertencentes ao operador local estejam **sempre acordados e prontos para receber tarefas/mensagens**, mesmo quando a lista de presença ainda não inclui seu `npub` ou após troca de conta Nostr; apenas agentes pertencentes a outra pessoa ficam adormecidos quando ela está offline.

### Added

- **Instalador Windows pronto (.exe)**: workflow automatizado `windows-installer.yml` com Inno Setup 6 gerando e publicando `Estacao-ai-Setup-win10-11-x64.exe` e `Estacao-ai-win10-11-x64.exe` diretamente nas releases.

## [0.7.0] — 2026-11-25

### Added

- **Novos papéis e estilos de pensamento para Agentes**: adicionados 7 novos estilos em **Chat** (*Pragmático*, *Criativo*, *Analítico*, *Estrategista*, *Empático*, *Advogado do Diabo* e *Contador de Histórias*) e 6 novos especialistas em **Projetos** (*Arquiteto de Software*, *Designer UI/UX*, *DevOps e Infraestrutura*, *Analista de Dados e Banco*, *Revisor de Código* e *Produto/PM*).
- **10 modelos 3D de cachorros com pelagem natural**: adicionadas 5 novas raças no Chalé 3D (**Husky Siberiano**, **Golden Retriever**, **Dálmata**, **Corgi** e **Shiba Inu**) e seletor de raça individual para cada agente; todos os cachorros mantêm suas cores naturais originais sem tingimento artificial por cor de IA.
- **Estante de Conhecimento interativa no Chalé 3D** (`GET /estacao/api/estante`): biblioteca de livros com busca, filtros (*Todos*, *Concluídos*, *Memória*, *Debates*) e leitor completo para consultar tarefas concluídas, páginas de memória e cadernos de debate.
- **Projetos 2D mais dinâmicos**: barra de progresso ao vivo no painel lateral **TAREFAS** (`concluídas / total (%)`), botão **▶ Rodar próxima** e atalhos rápidos de comando para o **Pensador**.
- **Documentação de Créditos e Licença MIT**: página dedicada atribuindo a base `ai-memory` a Fabio Akita (`Copyright (c) 2026 Fabio Akita`).

### Changed

- Repositório oficial migrado para `GutoD4C/estacao-ai` com histórico limpo (sem dados históricos antigos do `ai-memory`).
- Polimento visual geral em toda a interface da Estação e capturas de tela atualizadas no `README.md` e na documentação.
- Removidas menções externas a `Herdr` e `Buzz Agents` do Multi-Terminal, cabeçalhos e guias.
- **Grafo de Conhecimento** (`/web/graph`) e **Revisão de Aprendizado** (`/web/pending`) passam a exibir dados vivos da Estação (projetos, chats, agentes, tarefas concluídas, avaliações do Mediador e páginas recentes da memória).

### Fixed

- **Mediador pontuando todos os falantes**: em salas de Chat, o Mediador aguarda todos os participantes terminarem antes de sintetizar e garante a pontuação completa de cada agente que falou.
- **Abertura de Memória dos projetos (`/web`)**: corrigido o `Path` do cookie `estacao_operador` de `/web/` para `/web` (RFC 6265) com migração automática da sessão ativa.

## [0.6.0] — 2026-11-24

### Added

- **Atualização automática direto do GitHub**: verificação de novas releases com banner **Atualizar agora**, validação de `SHA256SUMS.txt` e aplicação automática.
- **Janela desktop dedicada**: `estacao-ai app` abre a Estação I.A em janela isolada sem barra de navegador.

## [0.5.0] — 2026-11-24

### Added

- Lançamento inicial da linha **Estação I.A** com Chalé 3D, personagens caninos, salas compartilhadas via Nostr (NIP-46/NIP-07), Projetos 2D coordenados pelo Pensador, quadro de TAREFAS e Multi-Terminal.
