# Política de Segurança — Estação I.A

A **Estação I.A** executa localmente (`127.0.0.1:49374`), orquestra CLIs de inteligência artificial instaladas na máquina do usuário, mantém memória persistente em SQLite/Markdown e oferece autenticação/compartilhamento via **Nostr**. Este documento define como relatar vulnerabilidades com responsabilidade e quais práticas de segurança adotar.

---

## 1. Versões suportadas

| Versão | Suporte a correções de segurança |
| --- | --- |
| `1.0.x` | Sim (lançamento oficial em produção) |
| `< 1.0.0` | Não |

---

## 2. Como reportar uma vulnerabilidade

**Não abra uma Issue pública** para relatar falhas de segurança, execução indevida de comandos em terminal PTY, vazamento de chaves Nostr (`nsec`) ou bypass de autenticação/isolamento.

Use um dos canais privados abaixo:

1. **GitHub Security Advisories (preferencial):** na aba **Security → Advisories → Report a vulnerability** do repositório `GutoD4C/estacao-ai`.
2. **Contato direto:** envie um e-mail para `gus95993@gmail.com` com o assunto `[SECURITY] Estação I.A — <resumo curto>`.

### Prazos esperados
- **Confirmação de recebimento:** até 48 horas.
- **Triagem inicial e severidade:** até 5 dias úteis.
- **Correção e release:** priorizada conforme criticidade, com publicação de pacote verificado por `SHA256SUMS.txt`.

---

## 3. Modelo de segurança e garantias do projeto

- **Execução estritamente local por padrão:** o painel web e o servidor HTTP vinculam-se a loopback (`127.0.0.1:49374`), sem expor o Multi-Terminal PTY nem a base de memória à rede externa.
- **Sanitização de privacidade na memória:** a base derivada do `ai-memory` (Fabio Akita) aplica sanitização de segredos antes de persistir observações e páginas da wiki.
- **Identidade descentralizada via Nostr:** autenticação suportada via **NIP-46** (QR Code / bunker remoto) e **NIP-07** (extensão de navegador), evitando exposição desnecessária de chaves privadas `nsec`.
- **Atualizações verificadas:** o atualizador automático (`estacao-ai upgrade` e botão **Atualizar agora**) valida a integridade dos pacotes oficiais contra `SHA256SUMS.txt` da release do GitHub antes de aplicar.
- **Varredura de segredos e análise estática:** o repositório conta com workflows de CI (`codeql.yml`, `secret-scan.yml` com `.gitleaks.toml`).

---

## 4. Checklist de endurecimento (*Hardening*) para uso diário

1. **Prefira NIP-46 ou NIP-07 ao entrar com Nostr:** evite colar sua `nsec` diretamente sempre que puder usar assinador externo (como Amber ou extensão NIP-07).
2. **Não exponha `127.0.0.1:49374` diretamente à internet:** a interface controla CLIs locais e Multi-Terminal PTY.
3. **Revise memórias exportadas antes de compartilhar:** ao exportar memórias de projeto em JSON, confirme que nenhum token ou dado confidencial do projeto foi incluído.
4. **Mantenha o aplicativo atualizado:** aplique as releases oficiais verificadas por `SHA256SUMS.txt`.

---

## 5. Escopo

- **Dentro do escopo:** crates Rust (`crates/*`), painel web Obsidian Glass, Multi-Terminal PTY, servidor MCP, hooks de agentes, autenticação Nostr, empacotamento (`.deb`/`.exe`) e mecanismo de atualização automática.
- **Fora do escopo:** vulnerabilidades das CLIs de IA de terceiros (Claude Code, Codex, Gemini CLI, Ollama etc.), relays Nostr públicos ou sistema operacional do usuário.
