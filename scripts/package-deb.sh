#!/usr/bin/env bash
# Empacota a Estação-ai em formato .deb (Debian / Ubuntu / Linux Mint)
# O pacote instala o atalho; o primeiro lançamento prepara os dados do usuário.
set -euo pipefail

REPO_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
VERSION="$(awk -F'"' '/^\[workspace\.package\]/{f=1} f&&/^version[[:space:]]*=/{print $2; exit}' "${REPO_DIR}/Cargo.toml")"
# A versão oficial 1.0.0 sucede os pacotes de desenvolvimento 1:1.x e 1:3.x.
DEB_EPOCH="${DEB_EPOCH:-2}"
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
    migrar_caminho_arquivo "$cfg" "/usr/local/lib/estacao-ai/estacao-ai" "/usr/bin/estacao-ai"
    migrar_caminho_arquivo "$cfg" "/usr/local/bin/estacao-ai" "/usr/bin/estacao-ai"
    # Cursor escapa `/` como `\/` em hooks.json.
    casa_esc="$(printf '%s' "$casa" | sed 's|/|\\/|g')"
    migrar_caminho_arquivo "$cfg" "${casa_esc}\/.local\/lib\/estacao-ai\/estacao-ai" "\/usr\/bin\/estacao-ai"
    migrar_caminho_arquivo "$cfg" "${casa_esc}\/.local\/bin\/estacao-ai" "\/usr\/bin\/estacao-ai"
    migrar_caminho_arquivo "$cfg" "${casa_esc}\/.cargo\/bin\/estacao-ai" "\/usr\/bin\/estacao-ai"
    migrar_caminho_arquivo "$cfg" "${casa_esc}\/bin\/estacao-ai" "\/usr\/bin\/estacao-ai"
    migrar_caminho_arquivo "$cfg" "\/usr\/local\/lib\/estacao-ai\/estacao-ai" "\/usr\/bin\/estacao-ai"
    migrar_caminho_arquivo "$cfg" "\/usr\/local\/bin\/estacao-ai" "\/usr\/bin\/estacao-ai"
  done
}

systemctl_usuario() {
  _su_nome="$1"
  _su_uid="$2"
  _su_casa="$3"
  shift 3
  [ -S "/run/user/$_su_uid/bus" ] && command -v systemctl >/dev/null 2>&1 || return 1
  runuser -u "$_su_nome" -- env \
    HOME="$_su_casa" \
    XDG_RUNTIME_DIR="/run/user/$_su_uid" \
    DBUS_SESSION_BUS_ADDRESS="unix:path=/run/user/$_su_uid/bus" \
    systemctl --user "$@"
}

# Confere pelo executável real (/proc/<pid>/exe) se o processo pertence à Estação I.A
# ou ao legado ai-memory. Nunca casa terminais, shells, Hermes ou outras ferramentas em ~/.local/bin.
eh_binario_estacao() {
  _eb_exe="$1"
  _eb_casa="$2"
  case "$_eb_exe" in
    /usr/lib/estacao-ai/estacao-ai \
    | /usr/bin/estacao-ai \
    | /usr/local/lib/estacao-ai/estacao-ai \
    | /usr/local/bin/estacao-ai \
    | /usr/local/bin/ai-memory \
    | /usr/local/bin/estacao-ai-desktop \
    | "$_eb_casa/.local/lib/estacao-ai/estacao-ai" \
    | "$_eb_casa/.local/lib/ai-memory/ai-memory" \
    | "$_eb_casa/.local/bin/estacao-ai" \
    | "$_eb_casa/.local/bin/ai-memory" \
    | "$_eb_casa/.local/bin/estacao-ai-desktop" \
    | "$_eb_casa/.cargo/bin/estacao-ai" \
    | "$_eb_casa/.cargo/bin/ai-memory" \
    | "$_eb_casa/.cargo/bin/estacao-ai-desktop" \
    | "$_eb_casa/bin/estacao-ai" \
    | "$_eb_casa/bin/ai-memory" \
    | "$_eb_casa/bin/estacao-ai-desktop")
      return 0
      ;;
  esac
  case "${_eb_exe##*/}" in
    estacao-ai|ai-memory|estacao-ai-desktop|estacao-ai.*|ai-memory.*)
      case "$_eb_exe" in
        /usr/lib/estacao-ai/*|/usr/local/lib/estacao-ai/*|/usr/local/bin/*|"$_eb_casa/.local/bin/"*|"$_eb_casa/.local/lib/estacao-ai/"*|"$_eb_casa/.local/lib/ai-memory/"*|"$_eb_casa/.cargo/bin/"*|"$_eb_casa/bin/"*)
          return 0
          ;;
      esac
      ;;
  esac
  return 1
}

# Encerra apenas processos do servidor/app/bandeja da Estação I.A (nunca mcp-bridge/hook em terminais abertos).
eh_processo_servidor_estacao() {
  _ep_pid="$1"
  _ep_exe="$2"
  case "${_ep_exe##*/}" in
    estacao-ai-desktop|estacao-ai-desktop.*) return 0 ;;
  esac
  [ -r "/proc/$_ep_pid/cmdline" ] || return 1
  if tr '\0' '\n' < "/proc/$_ep_pid/cmdline" 2>/dev/null | grep -Eqx 'serve|app|tray|service-host'; then
    return 0
  fi
  return 1
}

# Retorna 0 se encontrou e encerrou algum servidor/app antigo do usuário, 1 caso contrário.
encerrar_servidores_estacao_usuario() {
  _es_uid="$1"
  _es_casa="$2"
  _es_pids=""
  for _es_proc in /proc/[0-9]*; do
    _es_pid="${_es_proc#/proc/}"
    [ "$_es_pid" != "$$" ] || continue
    _es_puid="$(stat -c %u "$_es_proc" 2>/dev/null || true)"
    [ "$_es_puid" = "$_es_uid" ] || continue
    _es_exe="$(readlink "$_es_proc/exe" 2>/dev/null || true)"
    _es_exe="${_es_exe% (deleted)}"
    [ -n "$_es_exe" ] || continue
    eh_binario_estacao "$_es_exe" "$_es_casa" || continue
    eh_processo_servidor_estacao "$_es_pid" "$_es_exe" || continue
    _es_pids="$_es_pids $_es_pid"
  done
  [ -n "$_es_pids" ] || return 1

  for _es_pid in $_es_pids; do
    kill -TERM "$_es_pid" 2>/dev/null || true
  done

  _es_tentativa=0
  while [ "$_es_tentativa" -lt 15 ]; do
    _es_restantes=""
    for _es_pid in $_es_pids; do
      if kill -0 "$_es_pid" 2>/dev/null; then
        _es_restantes="$_es_restantes $_es_pid"
      fi
    done
    [ -n "$_es_restantes" ] || return 0
    _es_pids="$_es_restantes"
    sleep 0.2
    _es_tentativa=$((_es_tentativa + 1))
  done

  for _es_pid in $_es_pids; do
    kill -KILL "$_es_pid" 2>/dev/null || true
  done
  sleep 0.2
  return 0
}

# Remove vestígios antigos em nível de sistema (sem tocar em dados de usuário ou terminais).
for _sys_residuo in \
  /usr/local/bin/estacao-ai \
  /usr/local/bin/ai-memory \
  /usr/local/bin/estacao-ai-desktop \
  /usr/local/bin/estacao-ai.* \
  /usr/local/bin/ai-memory.* \
  /usr/lib/estacao-ai/*.old \
  /usr/lib/estacao-ai/*.new \
  /usr/lib/estacao-ai/*.anterior-* \
  /usr/lib/estacao-ai/*.bak \
  /usr/lib/estacao-ai/*.tmp \
  /usr/share/applications/ai-memory.desktop \
  /usr/share/applications/estacao-ai-desktop.desktop \
  /etc/xdg/autostart/ai-memory.desktop \
  /etc/xdg/autostart/estacao-ai-desktop.desktop
do
  [ -e "$_sys_residuo" ] || [ -L "$_sys_residuo" ] || continue
  rm -f -- "$_sys_residuo" 2>/dev/null || true
done
rm -rf -- /usr/local/lib/estacao-ai /usr/local/lib/ai-memory 2>/dev/null || true
if command -v systemctl >/dev/null 2>&1 && [ -d /run/systemd/system ]; then
  systemctl stop ai-memory.service >/dev/null 2>&1 || true
  systemctl disable ai-memory.service >/dev/null 2>&1 || true
  rm -f -- /etc/systemd/system/ai-memory.service 2>/dev/null || true
  if systemctl is-active --quiet estacao-ai.service 2>/dev/null; then
    systemctl restart estacao-ai.service >/dev/null 2>&1 || true
  fi
fi

# Remove cópias antigas em espaço de usuário, migra hooks/MCP para /usr/bin/estacao-ai,
# atualiza o atalho e reinicializa a aplicação já na nova versão sem afetar terminais.
getent passwd | while IFS=: read -r nome senha uid gid gecos casa shell; do
  case "$uid" in ''|*[!0-9]*) continue ;; esac
  [ "$uid" -ge 1000 ] && [ "$uid" -lt 60000 ] && [ -d "$casa" ] || continue

  estava_rodando=0
  if systemctl_usuario "$nome" "$uid" "$casa" is-active --quiet estacao-ai.service >/dev/null 2>&1 \
    || systemctl_usuario "$nome" "$uid" "$casa" is-active --quiet ai-memory.service >/dev/null 2>&1; then
    estava_rodando=1
  fi

  # Encerra serviços antigos/ativos da Estação I.A antes de limpar vestígios e subir a nova versão.
  if [ -S "/run/user/$uid/bus" ] && command -v systemctl >/dev/null 2>&1; then
    systemctl_usuario "$nome" "$uid" "$casa" stop ai-memory.service >/dev/null 2>&1 || true
    systemctl_usuario "$nome" "$uid" "$casa" stop estacao-ai.service >/dev/null 2>&1 || true
    unit_usuario="$casa/.config/systemd/user/estacao-ai.service"
    if [ -e "$unit_usuario" ] || [ -L "$unit_usuario" ]; then
      if grep -Fq "$casa/.local/" "$unit_usuario" 2>/dev/null \
        || grep -Fq "$casa/.cargo/" "$unit_usuario" 2>/dev/null \
        || grep -Fq "$casa/bin/" "$unit_usuario" 2>/dev/null \
        || grep -Fq "/usr/local/" "$unit_usuario" 2>/dev/null; then
        rm -f -- "$unit_usuario" "$casa/.config/systemd/user/default.target.wants/estacao-ai.service"
      fi
    fi
    rm -f -- "$casa/.config/systemd/user/ai-memory.service" "$casa/.config/systemd/user/default.target.wants/ai-memory.service"
    systemctl_usuario "$nome" "$uid" "$casa" daemon-reload >/dev/null 2>&1 || true
  fi

  # Encerra qualquer servidor/app antigo rodando fora do systemd (inclusive binário antigo já substituído).
  if encerrar_servidores_estacao_usuario "$uid" "$casa"; then
    estava_rodando=1
  fi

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
  if [ -f "$casa/.config/autostart/estacao-ai.desktop" ]; then
    if grep -Eq "$casa/(\.local|\.cargo|bin)|/usr/local/|ai-memory" "$casa/.config/autostart/estacao-ai.desktop" 2>/dev/null; then
      rm -f -- "$casa/.config/autostart/estacao-ai.desktop" 2>/dev/null || true
    fi
  fi
  rm -f -- \
    "$casa/.config/autostart/ai-memory.desktop" \
    "$casa/.config/autostart/estacao-ai-desktop.desktop" \
    "$casa/.local/share/applications/ai-memory.desktop" \
    "$casa/.local/share/applications/estacao-ai-desktop.desktop" \
    "$casa/.local/share/applications/estacao-ai.desktop" 2>/dev/null || true

  runuser -u "$nome" -- env HOME="$casa" /usr/lib/estacao-ai/instalar-atalho || true

  # Reinicializa a aplicação já na nova versão sem recarregar nem fechar terminais.
  if [ -S "/run/user/$uid/bus" ] && command -v systemctl >/dev/null 2>&1; then
    if [ "$estava_rodando" -eq 1 ] \
      || [ -d "$casa/.local/share/estacao-ai" ] \
      || systemctl_usuario "$nome" "$uid" "$casa" is-enabled --quiet estacao-ai.service >/dev/null 2>&1; then
      systemctl_usuario "$nome" "$uid" "$casa" enable estacao-ai.service >/dev/null 2>&1 || true
      systemctl_usuario "$nome" "$uid" "$casa" restart estacao-ai.service >/dev/null 2>&1 || true
    fi
  elif [ "$estava_rodando" -eq 1 ]; then
    runuser -u "$nome" -- env HOME="$casa" sh -c 'nohup /usr/bin/estacao-ai serve --transport http --enable-web >/dev/null 2>&1 </dev/null &' || true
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
