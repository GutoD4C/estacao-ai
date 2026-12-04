---
tags: [estacao-ai, arquitetura]
data-base: 04/12/2026
---
# Visão geral

A Estação-ai (versão **1.8.13**) é uma central local em visual **Obsidian Glass** que abre em uma guia normal do seu navegador para coordenar CLIs de IA instaladas na máquina (Claude Code, Codex, Antigravity, Gemini CLI, OpenCode, Pi, Ollama e outros) em salas de chat 2D/3D e projetos de software com memória persistente. O painel (`/web/`) utiliza autenticação descentralizada via **Nostr** (chave privada `nsec` / hex, QR Code NIP-46 ou extensão NIP-07) com sessão persistente e atualização automática pelo GitHub com verificação `SHA256SUMS.txt`.

```mermaid
flowchart LR
  Voce[Você no navegador] --> Web[Interface web /web]
  Web --> Estado[(estacao/estado.json)]
  Web -->|executa| CLI[CLIs: claude, codex, gemini, agy, opencode, ollama]
  CLI -->|hooks e memória automática| Memoria[(Memória do projeto + Grafo)]
  Memoria -->|contexto e regras| Web
  CLI -->|logs de limite| Consumo[Aba Consumo e uso]
```

## Telas
| Tela | Endereço | Nota |
|---|---|---|
| Chats e Chalé 3D | `/web/chat` | salas pessoais e compartilhadas (Nostr), debates, personagens caninos e Chalé 3D (somente Agentes de Chat) |
| Projetos | `/web/projetos` | [[Projetos e tarefas]] e seção **Memórias dos Projetos** (verificar, exportar/importar JSON e excluir) |
| Projeto expandido | `/web/projetos/<id>` | alternância entre **Modo Agentes** (Pensador + painel TAREFAS) e **Modo LLMs CLI direto**, além da aba **Terminal** (Multi-Terminal PTY 1x/2x/4x) e memória |
| Modelos de IA | `/web/modelos` | cadastros e seletores separados para **LLMs CLI diretas (Projetos)** e **Agentes de Chat** ([[Agentes]]) |
| Consumo e uso | `/web/consumo` | [[Consumo e limites]] com LLMs separadas acima dos Agentes |
| Documentação | `/web/docs` | guias e [[Tutorial completo]] integrados |
| Memória e Grafo | `/web/` e `/web/graph` | painel de memória, páginas Markdown e **Grafo de Conhecimento** (`LLMs → Agentes → Projetos → Regras/Decisões → Sessões`) |

> [!note] Rota `/terminal`
> A partir da versão **1.8.13**, o Multi-Terminal PTY fica concentrado na aba **Terminal** de cada projeto; a rota antiga `/terminal` redireciona automaticamente para **Projetos**.

## Onde ficam os dados
- **Estado da Estação** (agentes, projetos, tarefas, mensagens, contatos e sessões — com gravação atômica): `~/.local/share/estacao-ai/estacao/estado.json` (Linux) ou `%LOCALAPPDATA%\estacao-ai\estacao\estado.json` (Windows).
- **Memória** (páginas Markdown, sessões, grafo, tokens): banco SQLite e wiki em `~/.local/share/estacao-ai/` (Linux) ou `%LOCALAPPDATA%\estacao-ai\` (Windows).

Relacionadas: [[Chats e orquestração]], [[Projetos e tarefas]], [[Contextos e memória]].
