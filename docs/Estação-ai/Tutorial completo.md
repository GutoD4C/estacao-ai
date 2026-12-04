# Tutorial da Estação I.A

Este guia acompanha uma sessão de exemplo, da instalação à primeira tarefa. A versão atual do sistema é a **1.8.13**.

## 1. Instalação e execução

**Debian ou Ubuntu amd64.** Abra o pacote na central de aplicativos ou, na pasta do download, execute o comando abaixo. O APT resolve as dependências e instala o atalho no menu de aplicativos e na área de trabalho. [Baixar o pacote Debian 1.8.13](https://github.com/GutoD4C/estacao-ai/releases/download/estacao-1.8.13/estacao-ai_1.8.13_amd64.deb)

```sh
sudo apt install ./estacao-ai_1.8.13_amd64.deb
```

**Windows 10 e 11 x64.** Baixe e execute o [instalador Windows (.exe) 1.8.13](https://github.com/GutoD4C/estacao-ai/releases/download/estacao-1.8.13/Estacao-ai-Setup-win10-11-x64.exe) com sua conta habitual (sem precisar compilar nem usar comandos; também disponível como [executável portátil](https://github.com/GutoD4C/estacao-ai/releases/download/estacao-1.8.13/Estacao-ai-win10-11-x64.exe)) e abra **Estação-ai** na Área de Trabalho ou no Menu Iniciar.

O instalador cria o atalho executando `estacao-ai app`. Ele inicia o serviço local em loopback (`127.0.0.1:49374`, usado apenas pelo painel web, MCP e hooks locais) e abre a **Estação I.A em uma guia normal do seu navegador padrão** (Google Chrome, Edge ou Firefox, sem janela isolada). Você também pode acessar diretamente em [http://127.0.0.1:49374/web/chat](http://127.0.0.1:49374/web/chat). Quando houver uma nova release no GitHub, o topo do painel exibe o botão **Atualizar agora** com verificação `SHA256SUMS.txt`.

> **Compilando pelo código no Windows:** na pasta do repositório, rode `.\iniciar.ps1` (ou `.\iniciar.ps1 -Recompilar` após alterar o código). O script preserva a autenticação do servidor quando configurada e avisa quando o código-fonte for mais recente que o binário compilado.

## 2. Identidade e acesso com Nostr

A Estação adota o protocolo descentralizado **Nostr** para autenticação, presença e sincronização segura entre dispositivos e usuários, sem logins tradicionais em servidores centralizados.

- **Chave pública (`npub`)**: seu identificador público. É a chave que você compartilha com amigos e colegas para adicioná-los a projetos ou chats.
- **Chave privada (`nsec` ou hex de 64 caracteres)**: sua assinatura criptográfica que autentica você no sistema. Deve ser mantida em sigilo absoluto.

### Opções de acesso na tela inicial:
1. **Chave privada direta (`nsec1...` ou hex)**: informe sua chave secreta existente no campo de chave privada para autenticação instantânea e direta.
2. **Entrar com QR Code (NIP-46 / Nostr Connect)**: escaneie o QR Code usando um assinador móvel compatível com NIP-46 (como Amber no Android) ou clique em **Abrir no assinador deste dispositivo**.
3. **Extensão de navegador (NIP-07)**: conecte-se em 1 clique usando extensões como nos2x ou Alby.

![Tela de acesso com QR Code e opções de login Nostr](../images/modelo-001/entrar-por-qr.png)

A Estação conecta-se a relays Nostr online globais e de baixa latência para permitir que usuários em diferentes redes se encontrem e compartilhem chats e projetos. Sua sessão fica salva localmente por 30 dias. Para sair ou alternar chaves, utilize a opção **Trocar / Sair da conta Nostr**.

## 3. Configuração da equipe de IA

Instale e autentique no computador as ferramentas que pretende utilizar, como Codex CLI, Claude Code, Gemini CLI ou Ollama. Em **Modelos de IA**, confira quais ferramentas foram detectadas na sua máquina.

- Clique em **⚡ Configurar automático** para montar a equipe automaticamente a partir das ferramentas instaladas.
- Use **+ Adicionar modelo** para cadastrar agentes customizados com comandos e especialidades específicas.
- Clique em **⚡ Testar** no cartão de qualquer agente para verificar se a CLI local está respondendo prontamente.

![Modelos da aba Chat e papéis da equipe](../images/modelo-001/modelos.png)

A Estação mantém cadastros e seletores independentes para dois grupos isolados (impedindo envio cruzado entre eles):
- **Agentes de Chat**: voltados para reflexão, debates, mediação e diálogos em 2D ou no Chalé 3D, sem permissões de edição em repositórios.
- **LLMs CLI diretas e equipe de Projetos**: voltados para desenvolvimento de software em repositórios reais, tanto em **Modo Agentes** (Pensador + Desenvolvedor, Testador, QA/Segurança, Documentador e Publicador) quanto em **Modo LLMs CLI direto**.

## 4. Chats e Chalé 3D

Na aba **Chats**, organize suas conversas divididas entre **Pessoais** e **Compartilhados**:
- **Pessoais**: até 10 agentes por sala para conversas e debates individuais.
- **Compartilhados**: conecte-se com outros usuários via Nostr (`npub`). Para 2 participantes, o limite é de até 5 agentes por pessoa; para 3 ou mais participantes, até 3 agentes por pessoa.
- **Hibernação (*zzz*)**: se o proprietário de um agente estiver offline ou sair da sala compartilhada, os agentes pertencentes a ele entram em hibernação com partículas *zzz* e não podem ser acionados até que o dono retorne.

![Lista de salas com opções de Chat 2D, Compartilhar e Chalé 3D](../images/modelo-001/salas.png)

### Aceitar e compartilhar salas via Nostr
1. Ambas as pessoas adicionam a **npub** da outra na lista de contatos da Estação.
2. Na sala desejada, clique em **Compartilhar**, selecione o contato e salve.
3. O convidado clica na aba **Convites** e seleciona **Entrar na sala**. A sala compartilhada passa a constar na aba **Compartilhados**.

![Central de convites com nome da sala, autor e botão Entrar na sala](../images/modelo-001/convites.png)

### Conversa em 2D
Abra o **Chat 2D** para interagir em modo texto leve. Mencione agentes com `@Nome` ou inicie debates com `debate: <tema>`. O mediador pode avaliar o debate com pontuações automáticas de síntese e clareza.

![Conversa de demonstração no chat 2D](../images/modelo-001/chat-2d.png)

### Chalé 3D imersivo
Clique em **Entrar no Chalé 3D** para vivenciar o debate em um ambiente 3D estilizado:
- **Controles**: **WASD** para mover, **Mouse** para direcionar a visão, **Enter** ou **/** para abrir o chat, **Q** para avançar nos diálogos e **ESC** para acessar opções ou sair.
- **Personagens caninos**: os agentes ganham avatares de cachorros amigáveis em suas cores naturais originais, divididos em 10 raças: **Caramelo**, **Salsicha**, **Bulldog**, **Shih-tzu**, **Poodle**, **Husky Siberiano**, **Golden Retriever**, **Dálmata**, **Corgi** e **Shiba Inu**.
- **Estante de Conhecimento (Livros)**: aproxime-se da estante do Chalé e pressione **E** (ou abra pelo menu **ESC**) para folhear livros com tarefas concluídas, páginas da memória e cadernos de debate.
- **Comportamento e ambientação**: os cães descansam em almofadas aconchegantes pelo piso ou nos bancos de tora da fogueira externa, e podem segurar canecas e saborear café durante as discussões.
- **Foco de câmera e diálogo**: durante as falas, a câmera foca dinamicamente no cachorro que está discursando e exibe o texto lateral com suporte a rolagem do mouse e avanço pelo **Q**. Em salas compartilhadas, pular ou avançar falas exige o consenso dos participantes presentes.
- **Smart TV 3D**: pesquise vídeos do YouTube diretamente na interface da TV (busca HTTP nativa integrada) ou reproduza sons ambientes (fogueira, chuva, Lo-Fi relaxante).

![Vista do Chalé 3D com personagens caninos e Smart TV](../images/modelo-001/chale.png)

## 5. Projetos 2D de Alta Performance

A aba **Projetos** é totalmente focada em desenvolvimento e produtividade de código, com uma interface exclusivamente **2D** de alta velocidade (o ambiente 3D é desativado para projetos, garantindo foco e baixo consumo de recursos).

![Ambiente de Projetos com chat do Pensador, painel lateral TAREFAS e terminais](../images/modelo-001/projeto.png)

### Modo Agentes e Modo LLMs CLI direto
No topo de cada projeto, alterne livremente entre dois modos de operação:
- **Modo Agentes (Pensador como Coordenador Central)**: apenas o **Pensador** fala diretamente no chat geral do projeto, planeja a arquitetura e distribui tarefas para os especialistas no painel lateral **TAREFAS** (*pendente*, *executando*, *concluída*), com logs completos de cada execução.
- **Modo LLMs CLI direto**: converse diretamente com Codex, Claude Code, Gemini, Antigravity, OpenCode ou Ollama na pasta do projeto sem fracionar em papéis ou tarefas, escolhendo a LLM ativa pela barra superior ou via `@Nome`.

### Multi-Terminal PTY Integrado (aba Terminal do projeto)
Na versão **1.8.13**, o Multi-Terminal fica concentrado na aba **Terminal** de cada projeto (a rota antiga `/terminal` redireciona para **Projetos**):
- **PTY real interativo (`portable-pty` + `xterm.js`)**: até **16 sessões interativas simultâneas**, `scrollback` de 256 KiB e redimensionamento automático.
- **Layouts 1x, 2x e 4x**: alterne entre terminal único (`1x`), dois terminais lado a lado (`2x`) ou grade com até quatro terminais simultâneos (`4x`).
- **Controle completo por aba**: diretório de trabalho (`cwd`) independente já na pasta do projeto, renomeação, `Ctrl+C` e zoom de fonte.

### Memória, Exportação JSON e Grafo de Conhecimento
Os agentes utilizam o sistema de memória persistente da Estação:
- Páginas Markdown e decisões arquiteturais indexadas em SQLite com busca híbrida, além de vínculo automático na pasta do projeto e promoção de regras (`REGRA_PROJETO:` → `_rules/<slug>.md`).
- Seção **Memórias dos Projetos** para verificar páginas, exportar/importar em arquivo `.json` portátil (Mesclar ou Substituir) e excluir escopos individualmente.
- **Grafo de Conhecimento** com hierarquia completa (`LLMs → Agentes → Projetos & Memórias → Regras/Decisões/Gotchas → Sessões`).

## 6. Diagnóstico e Resolução de Problemas

| Situação | Causa Provável | O que fazer |
| --- | --- | --- |
| O painel não abre de imediato | O serviço local ainda está subindo no primeiro boot | Aguarde alguns segundos e recarregue a página `127.0.0.1:49374`. |
| Erro de conexão com relay Nostr | Relay temporariamente inacessível | Verifique sua conexão de internet; a Estação reconecta automaticamente em relays redundantes. |
| O agente falha ao executar | CLI ausente ou não autenticada no sistema operacional | Execute `estacao-ai doctor` ou teste a ferramenta diretamente na aba **Terminal** do projeto (`claude --version`, `codex --version`). |
| O QR Code NIP-46 expirou | Limite de tempo de segurança (2 minutos) atingido | Clique em gerar novo QR Code e aprove a autorização no aplicativo do celular. |
| Precisa atualizar para a última versão | Nova release disponível no GitHub | Clique em **Atualizar agora** na barra superior do painel ou execute `estacao-ai upgrade`. |

Os pacotes oficiais, notas de atualização e somas de verificação SHA-256 estão disponíveis na [página de releases da versão 1.8.13](https://github.com/GutoD4C/estacao-ai/releases/tag/estacao-1.8.13).
