---
tags: [estacao-ai, memoria, contexto]
data-base: 04/12/2026
---
# Contextos e memória

A Estação-ai junta dois tipos de contexto:

- **Contextos da Estação** (global e por projeto): ficam em `estacao/estado.json` e são **injetados pela Estação** no prompt de cada execução. Um agente aberto fora da Estação (direto no terminal) não os vê.
- **Memória de longo prazo**: páginas Markdown indexadas em SQLite com busca híbrida, regras, decisões, gotchas e sessões capturadas pelos hooks e pela memória automática da Estação, acessíveis também a qualquer agente com o MCP `estacao-ai`.

| Nível | Onde se edita | Alcance |
|---|---|---|
| Contexto global | Projetos → "Contexto global" | Todos os modelos, em todos os projetos |
| Contexto do projeto | Configurações do projeto | Todos os modelos daquele projeto |
| Memória ligada | Campo "Memória ligada" do projeto | Decisões, regras, gotchas e histórico capturados |

## Memória automática e promoção de Regras
- Os modelos rodam na pasta do projeto, então os hooks instalados e a própria Estação vinculam automaticamente o escopo de memória (`workspace/projeto`) e gravam as sessões em `sessions/estacao-<id>.md`.
- Regras registradas via `memory_write_page` (`_rules/<slug>.md`) ou marcadas como `REGRA_PROJETO: <Título> | <Descrição>` são promovidas automaticamente para `_rules/<slug>.md` (`tier: procedural`, `pinned: true`) e destacadas como nós **Regra** (`#f43f5e`) no **Grafo de Conhecimento**.
- No modal **Contextos & Memória** do projeto expandido você pode visualizar as páginas `_rules/`, `decisions/`, `gotchas/` e recentes da memória ligada, e gravar `.estacao-ai.toml` na pasta com 1 clique para vincular também sessões abertas fora da Estação.
- A Estação injeta automaticamente no prompt os resumos das regras globais (`default/_global`) e das regras/decisões/gotchas e páginas recentes da memória ligada.

## Gestão de Memórias dos Projetos (Verificar, Exportar, Importar e Excluir)
Na seção **Memórias dos Projetos** (tela **Projetos**):
- **Verificar**: inspeciona total de páginas e sessões, status do `.estacao-ai.toml`, projetos vinculados, busca por título/caminho/tipo (`rule`, `decision`, `gotcha`, `concept`, `procedure`, `session`, `note`) e visualização do conteúdo completo.
- **Exportar (individual ou em lote)**: exporta uma memória ou todas as selecionadas em um pacote portátil `.json` (`estacao-ai-memoria-v1`) com texto completo, regras, decisões, entidades, relações e links.
- **Importar memória**: lê o `.json` exportado em outra máquina ou workspace, permite conferir as páginas antes de confirmar e escolher entre **Mesclar** (preserva o existente; sempre usado para `default/_global`) ou **Substituir**.
- **Excluir / Ocultar**: remove permanentemente uma memória específica (a global `default/_global` é protegida) ou apenas oculta da lista de detectadas sem apagar os dados.

## Grafo de Conhecimento
Em `/web/graph`, o **Grafo de Conhecimento** organiza a relação entre todas as camadas da Estação com visualizações em **Clusters** e **Hierarquia**:

`LLMs (#eab308) → Agentes (#10b981) → Projetos & Memórias → Conhecimento durável (Regras, Decisões, Gotchas) → Sessões & Atividade`

Relacionadas: [[Projetos e tarefas]], [[Chats e orquestração]], [[Visão geral]].
