---
tags: [estacao-ai, projetos]
data-base: 04/12/2026
---
# Projetos e tarefas

![Workspace de projeto com chat do Pensador, painel lateral TAREFAS e multi-terminais](../images/modelo-001/projeto.png)

## Ver todos os projetos e criar um projeto
Na aba **Projetos** (`/web/projetos`) aparecem todos os projetos configurados na Estação-ai, os projetos detectados na memória (ativáveis em 1 clique) e a seção **Memórias dos Projetos** para verificar, exportar, importar em JSON ou excluir memórias.

Em **Projetos → + Novo projeto**:
1. Nome e descrição.
2. **Pasta onde os modelos trabalham** — normalmente o repositório do projeto. As CLIs rodam nessa pasta, então a memória automática e os hooks registram tudo no projeto certo.
3. **LLMs CLI e equipe designada** — escolha quais [[Agentes|LLMs CLI diretas ou agentes de Projetos]] participam (agentes de Chat ficam isolados e não podem ser vinculados a projetos).
4. **Memória ligada** — o escopo `workspace/projeto` da memória (ver [[Contextos e memória]]).
5. **Contexto do projeto** — diretrizes e instruções técnicas que serão consideradas por todos os modelos do projeto.

## Modo Agentes vs. Modo LLMs CLI direto
No topo do projeto expandido (e no modal de configuração), você pode alternar livremente entre dois modos de trabalho (`modo_llm_direto`):

- **Modo Agentes**: o **Pensador** atua como porta-voz exclusivo no chat principal, planeja a arquitetura e delega entregas para a equipe especialista no painel lateral **TAREFAS** (*pendente*, *executando*, *concluída* ou *erro*).
- **Modo LLMs CLI direto**: conversa direta com Codex, Claude Code, Gemini, Antigravity, OpenCode ou Ollama na pasta do projeto sem fracionar em papéis ou tarefas. Selecione a LLM ativa pela barra **LLMs CLI** acima do campo de mensagem ou mencione com `@Nome`, mantendo memória automática (`ai-memory`) e promoção de regras no Grafo.

## Evitar fragmentação de projetos na memória
- Crie um arquivo `.estacao-ai.toml` na raiz de cada repositório ativo (`estacao-ai project init` ou pelo modal **Contextos & Memória**) com `workspace` e `project` fixos.
- Instale os hooks com `--project-strategy repo-root` (`estacao-ai install-hooks --agent <agente> --project-strategy repo-root --apply`) para que subpastas (`frontend`, `backend`, `docs`) e *worktrees* sejam consolidados no projeto principal.
- Sempre que uma LLM executa em uma pasta de projeto, a Estação vincula automaticamente o escopo de memória, grava o registro em `sessions/estacao-<id>.md` e promove regras marcadas com `REGRA_PROJETO: <Título> | <Descrição>` para `_rules/<slug>.md` no Grafo de Conhecimento.
- Se algum projeto antigo ficou dividido ou acumulou pastas temporárias, organize com `estacao-ai merge-project`, `estacao-ai rename-project` e `estacao-ai purge-project`.

## Workspace 2D de alta performance
O ambiente de projetos é estritamente 2D (sem renderização 3D, garantindo agilidade e baixo uso de memória e CPU). A interface se organiza em:

- **Esquerda (Equipe & Status)**: lista as LLMs CLI e agentes do projeto, indicando o estado ao vivo (`online`, `executando`, `ocioso` ou `hibernando/zzz` caso o proprietário esteja offline em projetos compartilhados).
- **Centro (Chat e aba Terminal)**: alterna entre o chat principal (Pensador ou LLMs CLI diretas) e a aba **Terminal** do projeto.
- **Direita (Painel Lateral TAREFAS)**: no Modo Agentes, exibe a lista dinâmica de tarefas com acompanhamento em tempo real, status, botão `+ Nova tarefa`, reatribuição e logs completos de cada entrega.

## Multi-Terminal PTY integrado
A partir da versão **1.8.13**, o Multi-Terminal fica concentrado na aba **Terminal** de cada projeto (a rota global antiga `/terminal` redireciona automaticamente para **Projetos**):

- **PTY interativo real**: backend persistente baseado em `portable-pty` com emulador `xterm.js` + `FitAddon` embutido, suportando até **16 sessões interativas simultâneas**, stream SSE em tempo real (`scrollback` de 256 KiB por sessão) e redimensionamento automático.
- **Layouts 1x, 2x e 4x**: trabalhe com um terminal em tela cheia (`1x`), dois lado a lado (`2x`) ou grade de até quatro terminais simultâneos (`4x`).
- **Controle completo por aba**: diretório de trabalho (`cwd`) independente já aberto na pasta do projeto, renomeação de abas, `Ctrl+C` e zoom de fonte.

Relacionadas: [[Agentes]], [[Contextos e memória]], [[Visão geral]].
