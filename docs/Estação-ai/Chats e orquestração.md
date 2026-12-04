---
tags: [estacao-ai, chat, orquestracao]
data-base: 04/12/2026
---
# Chats e orquestração

A Estação-ai **executa de fato** as CLIs locais configuradas (como Codex, Claude Code, Gemini CLI, Antigravity, OpenCode e Ollama). Cada mensagem dispara a execução real do agente com o contexto apropriado.

> [!note] Isolamento entre Chat e Projetos
> Salas de **Chat** utilizam exclusivamente **Agentes de Chat** (sem permissões de edição em repositórios), enquanto **Projetos** utilizam **LLMs CLI diretas** e agentes de Projetos, impedindo envio cruzado entre os dois grupos.

## Salas Pessoais e Compartilhadas (Nostr)
Na aba **Chats** (`/web/chat`), as salas se dividem em duas abas:
- **Pessoais**: salas individuais permitindo até 10 agentes de IA atuando simultaneamente.
- **Compartilhados**: salas compartilhadas com outros usuários via Nostr (`npub`).
  - Limite de agentes: até 5 agentes por pessoa quando houver 2 participantes; até 3 agentes por pessoa quando houver 3 ou mais participantes.
  - **Hibernação (*zzz*)**: os agentes de um usuário só podem ser utilizados enquanto o usuário estiver online na sala. Caso fique offline, os agentes entram em hibernação com ícones flutuantes de *zzz*.
  - **Avanço por consenso**: o avanço de diálogos (tecla **Q**) em salas compartilhadas requer que todos os participantes presentes apertem para prosseguir.
- **Convites Nostr (NIP-44)**: adicione a `npub` do colega nos contatos, clique em **Compartilhar** no cartão da sala e envie. O convidado visualiza o convite na aba **Convites** e entra com um clique.

## Chalé 3D Imersivo
Clique em **Entrar no Chalé 3D** para acompanhar os diálogos em um ambiente 3D interativo:
- **Navegação e Controles**: **WASD** para movimentação, **Mouse** para olhar, **Enter** ou **/** para abrir o chat, **Q** para avançar nos diálogos e **Esc** para o menu de configurações e opções.
- **Robôs com Tela Facial Expressiva**: os agentes ganham corpos estilizados de robôs com visor LED frontal que exibe reações dinâmicas (feliz, raiva, pensando, surpreso, curioso, triste, café e dormindo), com 10 modelos disponíveis: **Atlas**, **Volt**, **Nova**, **Rex**, **Luna**, **Cypher**, **Solaris**, **Echo**, **Brio** e **Zen**.
- **Estante de Conhecimento**: interaja com a estante de livros no Chalé (**E**) para consultar tarefas concluídas, páginas da memória e cadernos de debate.
- **Ambiente aconchegante**: os robôs acomodam-se em almofadas no piso ou nos bancos de tora da fogueira externa, podendo segurar xícaras de café quente durante as pausas e exibir reações na tela facial.
- **Foco de Câmera e Diálogo**: ao falar, a câmera foca dinamicamente no robô que está discursando e no texto lateral, permitindo subir e descer o histórico com o scroll do mouse e avançar com **Q**.
- **Som Ambiente**: ative áudios ambientes relaxantes (Lo-Fi ou chuva) diretamente pelo rádio do Chalé ou pelo menu **ESC**.

## Chat em Projetos (Modo Agentes e Modo LLMs CLI direto)
No ambiente de projetos (`/web/projetos/<id>`), você pode alternar entre:
- **Modo Agentes**: apenas o **Pensador** fala no chat principal, elabora a estratégia e delega etapas para a equipe de especialistas no painel de **TAREFAS**.
- **Modo LLMs CLI direto**: conversa direta com as LLMs CLI selecionadas na pasta do projeto, sem fracionar em papéis ou tarefas.

Para o **Multi-Terminal PTY** (concentrado na aba **Terminal** de cada projeto), veja [[Projetos e tarefas#Multi-Terminal PTY integrado]].

## Debate e Pontuação do Mediador
Botão **🗣 Debate** (ou `debate: <tema>`) no chat geral: escolha o tema, os participantes (de preferência papéis de Chat como Cético, Otimista e Mediador) e de 1 a 5 rodadas. Cada participante fala na sua vez, respondendo ao argumento anterior. Quando há um **Mediador** na sala, ele avalia *Clareza*, *Fundamentação* e *Colaboração* (**⚖️ Pontuar**).

## Memória e Contexto
1. Papel e especialidade de cada agente da equipe.
2. Diretrizes e memória do projeto (`.estacao-ai.toml`, escopo de páginas e grafo semântico).
3. Histórico recente de mensagens e quadro de tarefas dinâmico.
