#!/usr/bin/env bash
# Empacota a Estação-ai em formato .deb (Debian / Ubuntu / Linux Mint)
# O pacote instala o atalho; o primeiro lançamento prepara os dados do usuário.
set -euo pipefail

REPO_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
VERSION="$(awk -F'"' '/^\[workspace\.package\]/{f=1} f&&/^version[[:space:]]*=/{print $2; exit}' "${REPO_DIR}/Cargo.toml")"
# Epoch 1 evita downgrade no APT para usuários vindos do .deb 3.4.9 (tag estacao-001.2).
DEB_EPOCH="${DEB_EPOCH:-1}"
DEB_VERSION="${DEB_EPOCH:+${DEB_EPOCH}:}${VERSION}"
ARCH="$(dpkg --print-architecture 2>/dev/null || echo amd64)"
BIN_PATH="${REPO_DIR}/target/release/estacao-ai"

if [ ! -f "${BIN_PATH}" ]; then
  echo "▸ Compilando estacao-ai (release)..."
  cargo build --locked --release --manifest-path "${REPO_DIR}/Cargo.toml" -p ai-memory-cli
fi

OUT_DIR="${REPO_DIR}/target/packages"
STAGE_DIR="${OUT_DIR}/deb-stage/estacao-ai_${VERSION}_${ARCH}"
rm -rf "${STAGE_DIR}"
mkdir -p \
  "${STAGE_DIR}/DEBIAN" \
  "${STAGE_DIR}/usr/bin" \
  "${STAGE_DIR}/usr/lib/estacao-ai" \
  "${STAGE_DIR}/usr/share/applications" \
  "${STAGE_DIR}/usr/share/icons/hicolor/256x256/apps" \
  "${STAGE_DIR}/usr/lib/systemd/user"

install -m 0755 "${BIN_PATH}" "${STAGE_DIR}/usr/lib/estacao-ai/estacao-ai"
cp -a "${REPO_DIR}/hooks" "${STAGE_DIR}/usr/lib/estacao-ai/hooks"
cp -a "${REPO_DIR}/scripts" "${STAGE_DIR}/usr/lib/estacao-ai/scripts"
install -m 0755 "${REPO_DIR}/packaging/desktop/instalar-atalho.sh" "${STAGE_DIR}/usr/lib/estacao-ai/instalar-atalho"
install -m 0644 "${REPO_DIR}/LICENSE" "${REPO_DIR}/NOTICE" "${STAGE_DIR}/usr/lib/estacao-ai/"
install -Dm644 "${REPO_DIR}/packaging/desktop/atalho-autostart.desktop" "${STAGE_DIR}/etc/xdg/autostart/estacao-ai-atalho.desktop"
ln -sf ../lib/estacao-ai/estacao-ai "${STAGE_DIR}/usr/bin/estacao-ai"

sed 's|^Exec=estacao-ai app$|Exec=/usr/bin/estacao-ai app|' "${REPO_DIR}/packaging/desktop/estacao-ai.desktop" > "${STAGE_DIR}/usr/share/applications/estacao-ai.desktop"
chmod 0644 "${STAGE_DIR}/usr/share/applications/estacao-ai.desktop"
install -m 0644 "${REPO_DIR}/docs/logo.png" "${STAGE_DIR}/usr/share/icons/hicolor/256x256/apps/estacao-ai.png"

cat > "${STAGE_DIR}/usr/lib/systemd/user/estacao-ai.service" <<'EOF'
[Unit]
Description=Estação-ai — Estação Orbital de Agentes e Memória
After=network.target

[Service]
Type=simple
ExecStart=/usr/bin/estacao-ai serve --transport http --enable-web
Restart=on-failure
RestartSec=3

[Install]
WantedBy=default.target
EOF

cat > "${STAGE_DIR}/DEBIAN/control" <<EOF
Package: estacao-ai
Version: ${DEB_VERSION}
Section: devel
Priority: optional
Architecture: ${ARCH}
Conflicts: ai-memory
Replaces: ai-memory
Depends: xdg-utils, xdg-user-dirs, ca-certificates
Recommends: python3-gi, gir1.2-gtk-3.0, gir1.2-webkit2-4.1, gir1.2-ayatanaappindicator3-0.1
Maintainer: GutoD4C <190434373+GutoD4C@users.noreply.github.com>
Homepage: https://github.com/GutoD4C/estacao-ai
Description: Estacao-ai — Aplicacao multi-agentes de IA com memoria por projeto e global
 Ambiente desktop e servidor local para orquestracao de agentes de IA (Claude,
 Codex, Gemini, OpenCode, Pi, Ollama), Lounge 3D e memoria persistente.
 Instala e configura automaticamente MCP, hooks, servico local e atalhos.
EOF

cat > "${STAGE_DIR}/DEBIAN/postinst" <<'EOF'
#!/bin/sh
set -e

if command -v update-desktop-database >/dev/null 2>&1; then
  update-desktop-database -q /usr/share/applications || true
fi
if command -v gtk-update-icon-cache >/dev/null 2>&1; then
  gtk-update-icon-cache -q -t -f /usr/share/icons/hicolor || true
fi

# Substituição literal (sem regex) preservando dono e permissões, evitando
# deixar hooks/MCP apontando para binários removidos em ~/.local/bin.
migrar_caminho_arquivo() {
  arquivo="$1"
  antigo="$2"
  novo="$3"
  [ -f "$arquivo" ] && [ ! -L "$arquivo" ] || return 0
  grep -Fq -- "$antigo" "$arquivo" 2>/dev/null || return 0
  tmp="${arquivo}.estacao-migrate.$$"
  if awk -v old="$antigo" -v rep="$novo" '
    BEGIN { olen = length(old) }
    {
      out = ""
      s = $0
      while ((idx = index(s, old)) > 0) {
        out = out substr(s, 1, idx - 1) rep
        s = substr(s, idx + olen)
      }
      print out s
    }
  ' "$arquivo" > "$tmp"; then
    chown --reference="$arquivo" "$tmp" 2>/dev/null || true
    chmod --reference="$arquivo" "$tmp" 2>/dev/null || true
    mv -f -- "$tmp" "$arquivo"
  else
    rm -f -- "$tmp"
  fi
}

migrar_configs_usuario() {
  casa="$1"
  for cfg in \
    "$casa/.gemini/config/hooks.json" \
    "$casa/.gemini/settings.json" \
    "$casa/.codex/hooks.json" \
    "$casa/.codex/config.toml" \
    "$casa/.claude/settings.json" \
    "$casa/.claude.json" \
    "$casa/.cursor/hooks.json" \
    "$casa/.cursor/mcp.json" \
    "$casa/.qwen/settings.json" \
    "$casa/.factory/hooks.json" \
    "$casa/.codebuddy/settings.json" \
    "$casa/.grok/hooks/estacao-ai.json" \
    "$casa/.config/opencode/plugins/estacao-ai.ts" \
    "$casa/.config/opencode/plugins/estacao-ai-opencode2.ts" \
    "$casa/.config/estacao-ai/config.toml" \
    "$casa/.gemini/antigravity/mcp/estacao-ai" \
    "$casa/.gemini/antigravity/mcp/estacao-ai.json" \
    "$casa/.gemini/antigravity-cli/mcp/estacao-ai" \
    "$casa/.gemini/antigravity-cli/mcp/estacao-ai.json"
  do
    [ -f "$cfg" ] && [ ! -L "$cfg" ] || continue
    migrar_caminho_arquivo "$cfg" "$casa/.local/lib/estacao-ai/estacao-ai" "/usr/bin/estacao-ai"
    migrar_caminho_arquivo "$cfg" "$casa/.local/lib/estacao-ai/scripts/" "/usr/lib/estacao-ai/scripts/"
    migrar_caminho_arquivo "$cfg" "$casa/.local/lib/estacao-ai/hooks/" "/usr/lib/estacao-ai/hooks/"
    migrar_caminho_arquivo "$cfg" "$casa/.local/bin/estacao-ai" "/usr/bin/estacao-ai"
    migrar_caminho_arquivo "$cfg" "$casa/.cargo/bin/estacao-ai" "/usr/bin/estacao-ai"
    migrar_caminho_arquivo "$cfg" "$casa/bin/estacao-ai" "/usr/bin/estacao-ai"
    # Cursor escapa `/` como `\/` em hooks.json.
    casa_esc="$(printf '%s' "$casa" | sed 's|/|\\/|g')"
    migrar_caminho_arquivo "$cfg" "${casa_esc}\/.local\/lib\/estacao-ai\/estacao-ai" "\/usr\/bin\/estacao-ai"
    migrar_caminho_arquivo "$cfg" "${casa_esc}\/.local\/bin\/estacao-ai" "\/usr\/bin\/estacao-ai"
    migrar_caminho_arquivo "$cfg" "${casa_esc}\/.cargo\/bin\/estacao-ai" "\/usr\/bin\/estacao-ai"
    migrar_caminho_arquivo "$cfg" "${casa_esc}\/bin\/estacao-ai" "\/usr\/bin\/estacao-ai"
  done
}

# Remove cópias antigas em espaço de usuário, migra hooks/MCP para /usr/bin/estacao-ai
# e atualiza o atalho de cada usuário real.
getent passwd | while IFS=: read -r nome senha uid gid gecos casa shell; do
  case "$uid" in ''|*[!0-9]*) continue ;; esac
  [ "$uid" -ge 1000 ] && [ "$uid" -lt 60000 ] && [ -d "$casa" ] || continue

  # Encerra serviços ou processos antigos em espaço de usuário (nunca /usr/bin/estacao-ai).
  if [ -S "/run/user/$uid/bus" ] && command -v systemctl >/dev/null 2>&1; then
    runuser -u "$nome" -- env XDG_RUNTIME_DIR="/run/user/$uid" systemctl --user stop ai-memory.service >/dev/null 2>&1 || true
    unit_usuario="$casa/.config/systemd/user/estacao-ai.service"
    if [ -e "$unit_usuario" ] || [ -L "$unit_usuario" ]; then
      if grep -Fq "$casa/.local/" "$unit_usuario" 2>/dev/null \
        || grep -Fq "$casa/.cargo/" "$unit_usuario" 2>/dev/null \
        || grep -Fq "$casa/bin/" "$unit_usuario" 2>/dev/null; then
        runuser -u "$nome" -- env XDG_RUNTIME_DIR="/run/user/$uid" systemctl --user stop estacao-ai.service >/dev/null 2>&1 || true
        rm -f -- "$unit_usuario" "$casa/.config/systemd/user/default.target.wants/estacao-ai.service"
      fi
    fi
    rm -f -- "$casa/.config/systemd/user/ai-memory.service" "$casa/.config/systemd/user/default.target.wants/ai-memory.service"
    runuser -u "$nome" -- env XDG_RUNTIME_DIR="/run/user/$uid" systemctl --user daemon-reload >/dev/null 2>&1 || true
  fi

  pkill -u "$uid" -f "$casa/\.local/(bin|lib/estacao-ai|lib/ai-memory)|$casa/\.cargo/bin/(estacao-ai|ai-memory)|$casa/bin/(estacao-ai|ai-memory)" >/dev/null 2>&1 || true

  # Migra referências de hooks/MCP antes de remover os binários sombra em espaço de usuário,
  # evitando exit 127 em Antigravity, Codex, Claude Code, Gemini, Cursor e demais agentes.
  migrar_configs_usuario "$casa"

  # Remove binários antigos em espaço de usuário sem tocar em ~/.local/share/estacao-ai (dados do usuário).
  for dir_bin in "$casa/.local/bin" "$casa/.cargo/bin" "$casa/bin"; do
    rm -f -- \
      "$dir_bin/estacao-ai" \
      "$dir_bin/estacao-ai (deleted)" \
      "$dir_bin/ai-memory" \
      "$dir_bin/estacao-ai-desktop" \
      "$dir_bin"/estacao-ai.* \
      "$dir_bin"/ai-memory.* 2>/dev/null || true
  done
  rm -rf -- "$casa/.local/lib/estacao-ai" "$casa/.local/lib/ai-memory" 2>/dev/null || true
  rm -f -- \
    "$casa/.config/autostart/ai-memory.desktop" \
    "$casa/.local/share/applications/ai-memory.desktop" \
    "$casa/.local/share/applications/estacao-ai.desktop" 2>/dev/null || true

  runuser -u "$nome" -- env HOME="$casa" /usr/lib/estacao-ai/instalar-atalho || true
  # Após instalar ou atualizar um desktop ativo, reinicia o serviço para usar o binário novo.
  if [ -S "/run/user/$uid/bus" ] && command -v systemctl >/dev/null 2>&1; then
    runuser -u "$nome" -- env XDG_RUNTIME_DIR="/run/user/$uid" systemctl --user try-restart estacao-ai.service || true
  fi
done
EOF
chmod 0755 "${STAGE_DIR}/DEBIAN/postinst"

cat > "${STAGE_DIR}/DEBIAN/prerm" <<'EOF'
#!/bin/sh
set -e

# Na remoção ou expurgo do pacote (nunca em upgrade), remove hooks, MCP, skills
# e serviço de usuário apontando para /usr/bin/estacao-ai, preservando os dados
# do usuário em ~/.local/share/estacao-ai.
case "$1" in
  remove|purge)
    getent passwd | while IFS=: read -r nome senha uid gid gecos casa shell; do
      case "$uid" in ''|*[!0-9]*) continue ;; esac
      [ "$uid" -ge 1000 ] && [ "$uid" -lt 60000 ] && [ -d "$casa" ] || continue

      if [ -x /usr/bin/estacao-ai ]; then
        if [ -S "/run/user/$uid/bus" ]; then
          runuser -u "$nome" -- env HOME="$casa" XDG_RUNTIME_DIR="/run/user/$uid" /usr/bin/estacao-ai uninstall --apply --yes >/dev/null 2>&1 || true
        else
          runuser -u "$nome" -- env HOME="$casa" /usr/bin/estacao-ai uninstall --apply --yes >/dev/null 2>&1 || true
        fi
      fi
      if [ -S "/run/user/$uid/bus" ] && command -v systemctl >/dev/null 2>&1; then
        runuser -u "$nome" -- env XDG_RUNTIME_DIR="/run/user/$uid" systemctl --user disable --now estacao-ai.service >/dev/null 2>&1 || true
      fi
      rm -f -- "$casa/.local/share/estacao-ai/.auto-setup-v1" 2>/dev/null || true
    done
    ;;
esac
exit 0
EOF
chmod 0755 "${STAGE_DIR}/DEBIAN/prerm"

DEB_FILE="${OUT_DIR}/estacao-ai_${VERSION}_${ARCH}.deb"
dpkg-deb --build --root-owner-group "${STAGE_DIR}" "${DEB_FILE}"
echo "✓ Pacote .deb auto-configurável gerado em: ${DEB_FILE}"
