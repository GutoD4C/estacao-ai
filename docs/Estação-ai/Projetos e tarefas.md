---
tags: [estacao-ai, projetos]
data-base: 24/11/2026
---
# Projetos e tarefas

![Workspace de projeto com chat do Pensador, painel lateral TAREFAS e multi-terminais](../images/modelo-001/projeto.png)

## Ver todos os projetos e criar um projeto
Na aba **Projetos** aparecem todos os projetos configurados na Estação-ai **e** os projetos já detectados na memória, que podem ser ativados em 1 clique.

Em **Projetos → + Novo projeto**:
1. Nome e descrição.
2. **Pasta onde os modelos trabalham** — normalmente o repositório do projeto. As CLIs rodam nessa pasta, então os hooks de memória registram tudo no projeto certo.
3. **Memória ligada** — o escopo `workspace/projeto` da memória (ver [[Contextos e memória]]).
4. **Contexto do projeto** — diretrizes técnicas para a LLM do núcleo. Depois de salvar, envie a primeira mensagem no chat para definir o objetivo.

## Evitar fragmentação de projetos na memória
- Crie um arquivo `.estacao-ai.toml` na raiz de cada repositório ativo (`estacao-ai project init`) com `workspace` e `project` fixos.
- Instale os hooks com `--project-strategy repo-root` (`estacao-ai install-hooks --agent <agente> --project-strategy repo-root --apply`) para que subpastas (`frontend`, `backend`, `docs`) e *worktrees* sejam consolidados no projeto principal.
- Se algum projeto antigo ficou dividido ou acumulou pastas temporárias, organize com `estacao-ai merge-project`, `estacao-ai rename-project` e `estacao-ai purge-project`.

## Workspace 2D de alta performance
Na coluna esquerda, abra **Núcleo .lua** para consultar o modelo ativo, o orçamento de tokens e os relatórios. O script personalizado fica em `estacao/projetos/<id>/kernel.lua` no diretório de dados. Restaurar o padrão faz o projeto voltar a usar o script embutido.

No centro, converse com o núcleo e responda às perguntas de confirmação. A aba de terminal mantém o diretório e o histórico de cada sessão e permite dividir a tela.

Na coluna **TAREFAS**, clique em **+ Nova tarefa** para informar o título e a descrição. Clique em **Executar com Núcleo** e acompanhe o andamento e o resultado no cartão.
