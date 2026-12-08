// Visualizador neural interativo e estruturado do Grafo de Conhecimento.
// Lê os nós, grupos e sinapses autorizados do SVG SSR (#estacao-grafo-svg) e renderiza
// um canvas HiDPI com 3 modos de organização (Clusters por Projeto, Neural e Hierarquia),
// filtro inteligente de ruído (Essencial vs Tudo), filtro por projeto, zoom/pan,
// detecção de colisão rótulo↔nó, inspetor lateral e modo expandido em tela cheia.

(function () {
  const svg = document.getElementById("estacao-grafo-svg");
  const container = document.getElementById("estacao-grafo-container");
  const mount = document.getElementById("estacao-grafo-neural");
  if (!svg || !container || !mount) return;

  const EPHEMERAL_KINDS = new Set(["Prompt", "Sessão", "Atividade", "Handoff"]);
  const HUB_KINDS = new Set(["Projeto", "Chat", "Memória", "Agente", "LLM"]);

  function safeHref(raw) {
    if (typeof raw !== "string") return "#";
    const trimmed = raw.trim();
    if (!trimmed || trimmed === "#" || trimmed.startsWith("//")) return "#";
    try {
      const url = new URL(trimmed, window.location.origin);
      if (url.origin === window.location.origin && (url.protocol === "http:" || url.protocol === "https:")) {
        const rel = url.pathname + url.search + url.hash;
        return rel.startsWith("/") && !rel.startsWith("//") ? rel : "#";
      }
    } catch (_) {}
    return "#";
  }

  function navigateSafeSameOrigin(raw) {
    const safe = safeHref(raw);
    if (safe === "#") return;
    const dest = new URL(safe, window.location.origin);
    if (
      dest.origin === window.location.origin &&
      (dest.protocol === "http:" || dest.protocol === "https:") &&
      dest.pathname.startsWith("/")
    ) {
      window.location.assign(dest.href);
    }
  }

  const rawNodes = Array.from(svg.querySelectorAll("g[data-idx]")).map((g, pos) => {
    const idx = Number.parseInt(g.getAttribute("data-idx") || String(pos), 10);
    const label = g.getAttribute("data-label") || (g.textContent || "").trim();
    const tooltip = g.getAttribute("data-tooltip") || label;
    const href = safeHref(g.getAttribute("data-href") || "#");
    const color = g.getAttribute("data-color") || "#3b82f6";
    const kind = g.getAttribute("data-kind") || "Nó";
    const group = (g.getAttribute("data-group") || "").trim();
    return {
      idx: Number.isFinite(idx) ? idx : pos,
      label,
      tooltip,
      href,
      color,
      kind,
      group,
      isEphemeral: EPHEMERAL_KINDS.has(kind),
      isHub: HUB_KINDS.has(kind),
      degree: 0,
      neighbors: new Set(),
      x: 0,
      y: 0,
      anchorX: 0,
      anchorY: 0,
      vx: 0,
      vy: 0,
      fx: null,
      fy: null,
    };
  });

  if (!rawNodes.length) return;

  const nodeByIdx = new Map();
  for (const n of rawNodes) nodeByIdx.set(n.idx, n);

  const edges = [];
  const edgeKeys = new Set();
  for (const line of svg.querySelectorAll("line[data-from][data-to]")) {
    const fromIdx = Number.parseInt(line.getAttribute("data-from") || "-1", 10);
    const toIdx = Number.parseInt(line.getAttribute("data-to") || "-1", 10);
    if (!nodeByIdx.has(fromIdx) || !nodeByIdx.has(toIdx) || fromIdx === toIdx) continue;
    const a = Math.min(fromIdx, toIdx);
    const b = Math.max(fromIdx, toIdx);
    const key = `${a}:${b}`;
    if (edgeKeys.has(key)) continue;
    edgeKeys.add(key);
    const na = nodeByIdx.get(fromIdx);
    const nb = nodeByIdx.get(toIdx);
    na.degree += 1;
    nb.degree += 1;
    na.neighbors.add(nb.idx);
    nb.neighbors.add(na.idx);
    edges.push({ from: na, to: nb });
  }

  svg.style.display = "none";
  svg.setAttribute("aria-hidden", "true");
  const staticLegend = document.getElementById("estacao-grafo-static-legend");
  if (staticLegend) staticLegend.style.display = "none";

  injectStyles();

  const kindsOrder = [];
  const kindCounts = new Map();
  const kindsMap = new Map();
  for (const n of rawNodes) {
    kindCounts.set(n.kind, (kindCounts.get(n.kind) || 0) + 1);
    if (!kindsMap.has(n.kind)) {
      kindsMap.set(n.kind, n.color);
      kindsOrder.push({ kind: n.kind, color: n.color });
    }
  }

  const groupNodesMap = new Map();
  for (const n of rawNodes) {
    if (!n.group) continue;
    if (!groupNodesMap.has(n.group)) groupNodesMap.set(n.group, []);
    groupNodesMap.get(n.group).push(n);
  }
  const clustersList = Array.from(groupNodesMap.entries())
    .map(([name, nodes]) => ({
      name,
      nodes,
      durableCount: nodes.filter((n) => !n.isEphemeral).length,
      cx: 0,
      cy: 0,
      radius: 100,
    }))
    .sort((a, b) => b.durableCount - a.durableCount || b.nodes.length - a.nodes.length || a.name.localeCompare(b.name));

  const essentialTotal = rawNodes.filter((n) => !n.isEphemeral).length;
  const ephemeralTotal = rawNodes.length - essentialTotal;
  const startEssentialOnly = rawNodes.length > 40 && essentialTotal >= 8 && ephemeralTotal >= 4;
  const defaultLayout = clustersList.length >= 2 ? "clusters" : "neural";

  const initialKinds = new Set(
    kindsOrder
      .map((k) => k.kind)
      .filter((k) => !startEssentialOnly || !EPHEMERAL_KINDS.has(k))
  );

  const state = {
    layoutMode: defaultLayout, // "clusters" | "neural" | "hierarchy"
    essentialOnly: startEssentialOnly,
    selectedGroup: "",
    expanded: false,
    paused: false,
    showAllLabels: false,
    settingsOpen: false,
    repulsion: 6400,
    linkDist: 140,
    nodeScale: 1.0,
    query: "",
    activeKinds: initialKinds,
    hoverIdx: null,
    selectedIdx: null,
    camX: 0,
    camY: 0,
    zoom: 1,
    draggingNode: null,
    panning: false,
    panStartX: 0,
    panStartY: 0,
    camStartX: 0,
    camStartY: 0,
    dragMoved: false,
    pulsePhase: 0,
    rafId: 0,
    energy: 1.0,
    userInteracted: false,
    width: 800,
    height: 520,
    dpr: Math.min(window.devicePixelRatio || 1, 2),
    hierarchyCols: [],
    bridgeBands: [],
  };

  function isNodeActiveByCategory(node) {
    return state.activeKinds.has(node.kind);
  }

  function isNodeInSelectedGroup(node) {
    if (!state.selectedGroup) return true;
    if (node.group === state.selectedGroup) return true;
    // Inclui pontes diretas (ex.: Agente ou página conectada ao projeto selecionado)
    for (const nbIdx of node.neighbors) {
      const nb = nodeByIdx.get(nbIdx);
      if (nb && nb.group === state.selectedGroup && isNodeActiveByCategory(nb)) {
        return true;
      }
    }
    return false;
  }

  function isNodeVisible(node) {
    return isNodeActiveByCategory(node) && isNodeInSelectedGroup(node);
  }

  function matchesQuery(node) {
    if (!state.query) return true;
    return (
      node.label.toLowerCase().includes(state.query) ||
      node.tooltip.toLowerCase().includes(state.query) ||
      node.group.toLowerCase().includes(state.query)
    );
  }

  function computeClusterLayout(spreadFactor) {
    const activeClusters = clustersList.filter((c) => c.nodes.some(isNodeVisible));
    const sharedNodes = rawNodes.filter((n) => !n.group && isNodeVisible(n));
    const hiddenNodes = rawNodes.filter((n) => !isNodeVisible(n));
    const scale = spreadFactor || 1.0;

    if (!activeClusters.length) {
      // Fallback circular se não houver clusters com nome
      const vis = rawNodes.filter(isNodeVisible);
      const goldenAngle = Math.PI * (3 - Math.sqrt(5));
      vis.forEach((n, i) => {
        const r = (45 + Math.sqrt(i + 1) * 44) * scale;
        const th = i * goldenAngle;
        n.anchorX = Math.cos(th) * r;
        n.anchorY = Math.sin(th) * r;
        n.x = n.anchorX;
        n.y = n.anchorY;
        n.vx = 0;
        n.vy = 0;
      });
      state.hierarchyCols = [];
      state.energy = 1.0;
      return;
    }

    const cols = Math.max(1, Math.ceil(Math.sqrt(activeClusters.length * 1.35)));
    const rows = Math.ceil(activeClusters.length / cols);

    // Estima o raio de cada ilha pelo número de nós visíveis dentro dela
    for (const cl of activeClusters) {
      const visInCl = cl.nodes.filter(isNodeVisible);
      cl.radius = Math.max(92, 68 + Math.sqrt(Math.max(1, visInCl.length)) * 34) * scale;
    }
    const maxR = activeClusters.reduce((acc, c) => Math.max(acc, c.radius), 110);
    const cellW = Math.max(330 * scale, maxR * 2.45);
    const cellH = Math.max(290 * scale, maxR * 2.25);

    const gridW = (cols - 1) * cellW;
    const gridH = (rows - 1) * cellH;

    activeClusters.forEach((cl, ci) => {
      const col = ci % cols;
      const row = Math.floor(ci / cols);
      // Deslocamento sutil em linhas alternadas para evitar linhas rígidas sobrepostas
      const stagger = row % 2 === 1 && cols > 2 ? cellW * 0.14 : 0;
      cl.cx = col * cellW - gridW / 2 + stagger;
      cl.cy = row * cellH - gridH / 2;

      const visInCl = cl.nodes.filter(isNodeVisible);
      const hubs = visInCl.filter((n) => n.kind === "Projeto" || n.kind === "Chat" || n.kind === "Memória");
      const durable = visInCl.filter((n) => !hubs.includes(n) && !n.isEphemeral);
      const ephemeral = visInCl.filter((n) => !hubs.includes(n) && n.isEphemeral);

      hubs.forEach((n, hi) => {
        if (hubs.length === 1) {
          n.anchorX = cl.cx;
          n.anchorY = cl.cy;
        } else {
          const ang = (hi / hubs.length) * Math.PI * 2 - Math.PI / 2;
          const r = 28 * scale;
          n.anchorX = cl.cx + Math.cos(ang) * r;
          n.anchorY = cl.cy + Math.sin(ang) * r;
        }
      });

      const innerR = Math.max(66, Math.min(118, 48 + durable.length * 9)) * scale;
      durable.forEach((n, di) => {
        const ang = (di / Math.max(1, durable.length)) * Math.PI * 2 - Math.PI / 2;
        n.anchorX = cl.cx + Math.cos(ang) * innerR;
        n.anchorY = cl.cy + Math.sin(ang) * innerR;
      });

      const outerR = innerR + (ephemeral.length > 0 ? 54 * scale : 0);
      ephemeral.forEach((n, ei) => {
        const ang = (ei / Math.max(1, ephemeral.length)) * Math.PI * 2 + 0.35;
        n.anchorX = cl.cx + Math.cos(ang) * outerR;
        n.anchorY = cl.cy + Math.sin(ang) * outerR;
      });

      for (const n of visInCl) {
        n.x = n.anchorX;
        n.y = n.anchorY;
        n.vx = 0;
        n.vy = 0;
      }
    });

    // Posiciona pontes compartilhadas em faixas separadas: LLMs acima e Agentes abaixo
    state.bridgeBands = [];
    if (sharedNodes.length) {
      const sharedLlms = sharedNodes.filter((n) => n.kind === "LLM");
      const sharedAgents = sharedNodes.filter((n) => n.kind === "Agente");
      const sharedOthers = sharedNodes.filter((n) => n.kind !== "LLM" && n.kind !== "Agente");
      const bands = [];
      if (sharedLlms.length) bands.push({ title: "LLMs", nodes: sharedLlms, color: "#eab308" });
      if (sharedAgents.length) bands.push({ title: "Agentes", nodes: sharedAgents, color: "#10b981" });
      if (sharedOthers.length) bands.push({ title: "Compartilhados", nodes: sharedOthers, color: "#94a3b8" });

      const baseTopY = -gridH / 2 - maxR - 115 * scale;
      const bandGap = 104 * scale;

      bands.forEach((band, bi) => {
        const yCenter = baseTopY - (bands.length - 1 - bi) * bandGap;
        const spacing = Math.min(220, Math.max(125, (cols * cellW) / Math.max(2, band.nodes.length)));
        const span = (band.nodes.length - 1) * spacing;
        band.nodes.forEach((n, i) => {
          n.anchorX = i * spacing - span / 2;
          n.anchorY = yCenter + (band.nodes.length > 4 && i % 2 === 1 ? -18 : 0);
          n.x = n.anchorX;
          n.y = n.anchorY;
          n.vx = 0;
          n.vy = 0;
        });
        state.bridgeBands.push({
          title: `${band.title} (${band.nodes.length})`,
          color: band.color,
          nodes: band.nodes,
        });
      });
    }

    for (const n of hiddenNodes) {
      n.anchorX = 0;
      n.anchorY = 0;
    }
    state.hierarchyCols = [];
    state.energy = 1.0;
  }

  function computeHierarchyLayout() {
    const colDefs = [
      { title: "LLMs", match: (n) => n.kind === "LLM" },
      { title: "Agentes", match: (n) => n.kind === "Agente" },
      { title: "Projetos & Memórias", match: (n) => n.kind === "Projeto" || n.kind === "Chat" || n.kind === "Memória" },
      { title: "Conhecimento durável", match: (n) => !n.isEphemeral && n.kind !== "Projeto" && n.kind !== "Chat" && n.kind !== "Memória" && n.kind !== "Agente" && n.kind !== "LLM" },
      { title: "Sessões & Atividade", match: (n) => n.isEphemeral },
    ];

    const populated = [];
    for (const def of colDefs) {
      const list = rawNodes
        .filter((n) => isNodeVisible(n) && def.match(n))
        .sort((a, b) => a.group.localeCompare(b.group) || b.degree - a.degree || a.label.localeCompare(b.label));
      if (list.length) populated.push({ title: def.title, nodes: list });
    }

    const colSpacing = 330;
    const totalW = (populated.length - 1) * colSpacing;
    state.hierarchyCols = [];
    state.bridgeBands = [];

    populated.forEach((col, ci) => {
      const x = ci * colSpacing - totalW / 2;
      const stepY = col.nodes.length > 18 ? 42 : 52;
      const totalH = (col.nodes.length - 1) * stepY;
      col.nodes.forEach((n, ri) => {
        n.anchorX = x;
        n.anchorY = ri * stepY - totalH / 2;
        n.x = n.anchorX;
        n.y = n.anchorY;
        n.vx = 0;
        n.vy = 0;
      });
      state.hierarchyCols.push({ title: col.title, x, topY: -totalH / 2 - 48 });
    });

    state.energy = 0.65;
  }

  function applyLayout(mode, fitImmediately) {
    state.layoutMode = mode;
    for (const [m, b] of layoutButtons) {
      b.classList.toggle("eg-btn-active", m === mode);
    }
    if (mode === "hierarchy") {
      computeHierarchyLayout();
    } else if (mode === "clusters") {
      computeClusterLayout(state.expanded ? 1.18 : 1.0);
      for (let i = 0; i < 36; i++) stepPhysics(0.75);
    } else {
      computeClusterLayout(state.expanded ? 1.25 : 1.05);
      state.bridgeBands = [];
      for (let i = 0; i < 65; i++) stepPhysics(0.85);
    }
    if (fitImmediately !== false) fitView(true);
  }

  // Construção da UI do palco neural
  const shell = el("div", "eg-shell");
  const toolbar = el("div", "eg-toolbar");
  const leftTools = el("div", "eg-tools-group");
  const rightTools = el("div", "eg-tools-group");

  const searchInput = document.createElement("input");
  searchInput.type = "search";
  searchInput.placeholder = "Filtrar neurônios…";
  searchInput.className = "eg-search";
  searchInput.setAttribute("aria-label", "Buscar nó no grafo");

  const groupSelect = document.createElement("select");
  groupSelect.className = "eg-select";
  groupSelect.setAttribute("aria-label", "Filtrar por projeto ou grupo");
  const optAll = document.createElement("option");
  optAll.value = "";
  optAll.textContent = svg.dataset.mode === "project" ? "Todas as áreas" : `Todos os projetos (${clustersList.length})`;
  groupSelect.append(optAll);
  for (const cl of clustersList) {
    const opt = document.createElement("option");
    opt.value = cl.name;
    opt.textContent = `${cl.name} (${cl.nodes.length})`;
    groupSelect.append(opt);
  }
  if (!clustersList.length) groupSelect.hidden = true;

  const statsBadge = el("span", "eg-stats");

  const layoutButtons = new Map();
  const btnLayoutClusters = toolBtn("⊞ Clusters", "Agrupar por projeto / área", () => applyLayout("clusters", true));
  const btnLayoutNeural = toolBtn("◎ Neural", "Simulação orgânica livre", () => applyLayout("neural", true));
  const btnLayoutHier = toolBtn("⫶ Hierarquia", "Organizar em colunas estruturadas", () => applyLayout("hierarchy", true));
  layoutButtons.set("clusters", btnLayoutClusters);
  layoutButtons.set("neural", btnLayoutNeural);
  layoutButtons.set("hierarchy", btnLayoutHier);
  if (!clustersList.length) btnLayoutClusters.hidden = true;

  const btnEssential = toolBtn(
    state.essentialOnly ? "✦ Essencial" : "◈ Mostrar tudo",
    "Alternar entre visão limpa (sem prompts/sessões) e todos os nós",
    () => {
      state.essentialOnly = !state.essentialOnly;
      syncEssentialFilter();
    }
  );
  if (ephemeralTotal === 0) btnEssential.hidden = true;

  const btnZoomOut = toolBtn("−", "Diminuir zoom", () => zoomBy(0.82));
  const btnZoomReset = toolBtn("⌖ Ajustar", "Ajustar todo o grafo à janela", () => fitView(true));
  const btnZoomIn = toolBtn("+", "Aumentar zoom", () => zoomBy(1.22));
  const btnReorg = toolBtn("↻ Reorganizar", "Redistribuir nós no modo atual", () => {
    state.paused = false;
    btnPause.textContent = "⏸ Pausar";
    applyLayout(state.layoutMode, true);
  });
  const btnPause = toolBtn("⏸ Pausar", "Pausar ou retomar a simulação neural", () => {
    state.paused = !state.paused;
    btnPause.textContent = state.paused ? "▶ Animar" : "⏸ Pausar";
    if (!state.paused) state.energy = Math.max(state.energy, 0.45);
  });
  const btnConfig = toolBtn("⚙ Ajustar", "Parâmetros da simulação", () => {
    state.settingsOpen = !state.settingsOpen;
    settingsPop.hidden = !state.settingsOpen;
    btnConfig.setAttribute("aria-expanded", String(state.settingsOpen));
  });
  btnConfig.setAttribute("aria-expanded", "false");

  const btnExpand = document.createElement("button");
  btnExpand.type = "button";
  btnExpand.className = "eg-btn eg-btn-primary";
  btnExpand.textContent = "⛶ Expandir grafo";
  btnExpand.title = "Expandir visualizador neural em tela cheia (F)";
  btnExpand.addEventListener("click", () => toggleExpanded());

  leftTools.append(searchInput, groupSelect, btnEssential, statsBadge);
  rightTools.append(
    btnLayoutClusters,
    btnLayoutNeural,
    btnLayoutHier,
    btnZoomOut,
    btnZoomReset,
    btnZoomIn,
    btnReorg,
    btnPause,
    btnConfig,
    btnExpand
  );
  toolbar.append(leftTools, rightTools);

  // Barra de legenda/filtros por categoria com contadores
  const legendBar = el("div", "eg-legend");
  const kindButtons = new Map();
  for (const item of kindsOrder) {
    const chip = document.createElement("button");
    chip.type = "button";
    chip.className = state.activeKinds.has(item.kind) ? "eg-chip active" : "eg-chip";
    const dot = el("span", "eg-chip-dot");
    dot.style.background = item.color;
    const count = kindCounts.get(item.kind) || 0;
    chip.append(dot, document.createTextNode(`${item.kind} (${count})`));
    chip.addEventListener("click", () => {
      if (state.activeKinds.has(item.kind)) {
        if (state.activeKinds.size > 1) state.activeKinds.delete(item.kind);
      } else {
        state.activeKinds.add(item.kind);
      }
      state.essentialOnly = Array.from(EPHEMERAL_KINDS).every((k) => !state.activeKinds.has(k));
      syncUiAfterFilterChange();
    });
    kindButtons.set(item.kind, chip);
    legendBar.append(chip);
  }

  function syncEssentialFilter() {
    for (const k of kindsOrder.map((item) => item.kind)) {
      if (EPHEMERAL_KINDS.has(k)) {
        if (state.essentialOnly) state.activeKinds.delete(k);
        else state.activeKinds.add(k);
      } else {
        state.activeKinds.add(k);
      }
    }
    syncUiAfterFilterChange();
  }

  function syncUiAfterFilterChange() {
    for (const [k, b] of kindButtons) {
      b.classList.toggle("active", state.activeKinds.has(k));
    }
    btnEssential.textContent = state.essentialOnly ? "✦ Essencial" : "◈ Mostrar tudo";
    btnEssential.classList.toggle("eg-btn-active", state.essentialOnly);
    updateVisibilityStats();
    applyLayout(state.layoutMode, true);
  }

  groupSelect.addEventListener("change", () => {
    state.selectedGroup = groupSelect.value;
    state.selectedIdx = null;
    renderInspector();
    updateVisibilityStats();
    applyLayout(state.layoutMode, true);
  });

  // Área principal (Canvas + Popover de Física + Painel Inspetor lateral)
  const stageWrap = el("div", "eg-stage-wrap");
  const canvasWrap = el("div", "eg-canvas-wrap");
  const canvas = document.createElement("canvas");
  canvas.className = "eg-canvas";
  canvas.setAttribute("role", "application");
  canvas.setAttribute("aria-label", "Visualizador neural interativo do grafo de conhecimento");

  const hintBar = el("div", "eg-hint");
  hintBar.textContent = "Arraste nós ou o fundo · Roda para zoom · Clique para fixar sinapses · Duplo clique para abrir";

  // Popover Graph Settings
  const settingsPop = el("div", "eg-settings");
  settingsPop.hidden = true;
  settingsPop.append(
    makeSlider("Repulsão neural", 2000, 16000, 250, state.repulsion, (v) => {
      state.repulsion = v;
      state.energy = 0.7;
    }),
    makeSlider("Distância das sinapses", 60, 280, 10, state.linkDist, (v) => {
      state.linkDist = v;
      state.energy = 0.7;
    }),
    makeSlider("Tamanho dos nós", 0.7, 1.8, 0.1, state.nodeScale, (v) => {
      state.nodeScale = v;
    }),
    makeToggle("Sempre mostrar rótulos", state.showAllLabels, (checked) => {
      state.showAllLabels = checked;
    })
  );

  canvasWrap.append(canvas, settingsPop, hintBar);

  // Painel inspetor lateral (aparece no hover/seleção e fica fixo quando expandido)
  const inspector = el("aside", "eg-inspector");
  inspector.hidden = true;
  stageWrap.append(canvasWrap, inspector);

  shell.append(toolbar, legendBar, stageWrap);
  mount.replaceChildren(shell);

  searchInput.addEventListener("input", () => {
    state.query = searchInput.value.trim().toLowerCase();
    updateVisibilityStats();
    if (state.query) {
      const first = rawNodes.find(
        (n) => isNodeVisible(n) && matchesQuery(n)
      );
      if (first) {
        state.selectedIdx = first.idx;
        renderInspector();
      }
    }
  });

  function isDarkMode() {
    return document.documentElement.classList.contains("dark");
  }

  function updateVisibilityStats() {
    const visNodes = rawNodes.filter((n) => isNodeVisible(n) && matchesQuery(n));
    const visSet = new Set(visNodes.map((n) => n.idx));
    const visEdges = edges.filter((e) => visSet.has(e.from.idx) && visSet.has(e.to.idx));
    const hiddenNote = rawNodes.length > visNodes.length ? ` (de ${rawNodes.length})` : "";
    statsBadge.textContent = `${visNodes.length} nó(s)${hiddenNote} · ${visEdges.length} sinapse(s)`;
  }

  function nodeRadius(node) {
    const hubBoost = node.isHub ? 2.2 : 0;
    const base = (4.6 + hubBoost + Math.min(10.5, Math.sqrt(node.degree) * 3.8)) * state.nodeScale;
    const focus = state.hoverIdx === node.idx || state.selectedIdx === node.idx;
    return focus ? base + 2.5 : base;
  }

  function screenToWorld(sx, sy) {
    return {
      x: (sx - state.width / 2) / state.zoom + state.camX,
      y: (sy - state.height / 2) / state.zoom + state.camY,
    };
  }

  function worldToScreen(wx, wy) {
    return {
      x: (wx - state.camX) * state.zoom + state.width / 2,
      y: (wy - state.camY) * state.zoom + state.height / 2,
    };
  }

  function resizeCanvas() {
    const rawW = canvasWrap.clientWidth || canvasWrap.getBoundingClientRect().width;
    const rawH = canvasWrap.clientHeight || canvasWrap.getBoundingClientRect().height;
    const nextW = Math.max(320, Math.floor(rawW));
    const nextH = Math.max(320, Math.floor(rawH));
    const nextDpr = Math.min(window.devicePixelRatio || 1, 2);
    const bufW = Math.floor(nextW * nextDpr);
    const bufH = Math.floor(nextH * nextDpr);

    const prevW = state.width;
    const prevH = state.height;
    state.width = nextW;
    state.height = nextH;
    state.dpr = nextDpr;

    if (canvas.width !== bufW || canvas.height !== bufH) {
      canvas.width = bufW;
      canvas.height = bufH;
      if (!state.userInteracted && (Math.abs(nextW - prevW) > 8 || Math.abs(nextH - prevH) > 8)) {
        fitView(true);
      }
      draw();
    }
  }

  function zoomBy(factor, clientX, clientY) {
    const prevZoom = state.zoom;
    const nextZoom = Math.min(3.8, Math.max(0.18, prevZoom * factor));
    if (clientX !== undefined && clientY !== undefined) {
      const rect = canvas.getBoundingClientRect();
      const sx = clientX - rect.left;
      const sy = clientY - rect.top;
      const before = screenToWorld(sx, sy);
      state.zoom = nextZoom;
      const after = screenToWorld(sx, sy);
      state.camX += before.x - after.x;
      state.camY += before.y - after.y;
    } else {
      state.zoom = nextZoom;
    }
  }

  function fitView(animateCenter) {
    const vis = rawNodes.filter(isNodeVisible);
    if (!vis.length) return;
    let minX = Infinity, maxX = -Infinity, minY = Infinity, maxY = -Infinity;
    for (const n of vis) {
      if (n.x < minX) minX = n.x;
      if (n.x > maxX) maxX = n.x;
      if (n.y < minY) minY = n.y;
      if (n.y > maxY) maxY = n.y;
    }
    const spanX = Math.max(220, maxX - minX + 180);
    const spanY = Math.max(220, maxY - minY + 180);
    const padRatio = state.expanded ? 0.84 : 0.88;
    const scale = Math.min((state.width * padRatio) / spanX, (state.height * padRatio) / spanY);
    state.zoom = Math.min(1.55, Math.max(0.22, scale));
    if (animateCenter !== false) {
      state.camX = (minX + maxX) / 2;
      state.camY = (minY + maxY) / 2;
    }
  }

  function toggleExpanded(forceValue) {
    const next = forceValue !== undefined ? Boolean(forceValue) : !state.expanded;
    if (next === state.expanded) return;
    state.expanded = next;
    shell.classList.toggle("eg-expanded", next);
    document.body.classList.toggle("eg-lock-scroll", next);
    btnExpand.textContent = next ? "✕ Reduzir" : "⛶ Expandir grafo";
    btnExpand.title = next ? "Voltar ao tamanho normal (Esc)" : "Expandir visualizador neural em tela cheia (F)";

    if (next) {
      state.repulsion = Math.max(state.repulsion, 8200);
      state.linkDist = Math.max(state.linkDist, 165);
    } else {
      state.repulsion = Math.min(state.repulsion, 6400);
      state.linkDist = Math.min(state.linkDist, 140);
    }
    state.energy = Math.max(state.energy, 0.55);

    requestAnimationFrame(() => {
      resizeCanvas();
      applyLayout(state.layoutMode, true);
      renderInspector();
    });
  }

  function findNodeAtScreen(sx, sy) {
    const world = screenToWorld(sx, sy);
    let best = null;
    let bestDist = Infinity;
    for (let i = rawNodes.length - 1; i >= 0; i--) {
      const n = rawNodes[i];
      if (!isNodeVisible(n)) continue;
      const r = nodeRadius(n) + 7 / Math.max(0.4, state.zoom);
      const dx = world.x - n.x;
      const dy = world.y - n.y;
      const dist = Math.hypot(dx, dy);
      if (dist <= r && dist < bestDist) {
        best = n;
        bestDist = dist;
      }
    }
    return best;
  }

  // Eventos do Canvas (Pan, Drag, Zoom, Clique, Duplo clique)
  canvas.addEventListener("wheel", (ev) => {
    ev.preventDefault();
    state.userInteracted = true;
    const factor = ev.deltaY < 0 ? 1.12 : 0.89;
    zoomBy(factor, ev.clientX, ev.clientY);
  }, { passive: false });

  canvas.addEventListener("pointerdown", (ev) => {
    if (ev.button !== 0) return;
    state.userInteracted = true;
    canvas.setPointerCapture(ev.pointerId);
    const rect = canvas.getBoundingClientRect();
    const sx = ev.clientX - rect.left;
    const sy = ev.clientY - rect.top;
    const hit = findNodeAtScreen(sx, sy);
    state.dragMoved = false;
    state.panStartX = ev.clientX;
    state.panStartY = ev.clientY;

    if (hit) {
      state.draggingNode = hit;
      hit.fx = hit.x;
      hit.fy = hit.y;
      state.energy = Math.max(state.energy, 0.55);
      canvas.style.cursor = "grabbing";
    } else {
      state.panning = true;
      state.camStartX = state.camX;
      state.camStartY = state.camY;
      canvas.style.cursor = "grabbing";
    }
  });

  canvas.addEventListener("pointermove", (ev) => {
    const rect = canvas.getBoundingClientRect();
    const sx = ev.clientX - rect.left;
    const sy = ev.clientY - rect.top;
    const distMoved = Math.hypot(ev.clientX - state.panStartX, ev.clientY - state.panStartY);
    if (distMoved > 3) state.dragMoved = true;

    if (state.draggingNode) {
      const w = screenToWorld(sx, sy);
      state.draggingNode.fx = w.x;
      state.draggingNode.fy = w.y;
      state.draggingNode.x = w.x;
      state.draggingNode.y = w.y;
      state.energy = Math.max(state.energy, 0.55);
      return;
    }

    if (state.panning) {
      state.camX = state.camStartX - (ev.clientX - state.panStartX) / state.zoom;
      state.camY = state.camStartY - (ev.clientY - state.panStartY) / state.zoom;
      return;
    }

    const hit = findNodeAtScreen(sx, sy);
    const nextHover = hit ? hit.idx : null;
    if (nextHover !== state.hoverIdx) {
      state.hoverIdx = nextHover;
      canvas.style.cursor = hit ? "pointer" : "grab";
    }
  });

  function endPointer(ev) {
    if (canvas.hasPointerCapture(ev.pointerId)) {
      canvas.releasePointerCapture(ev.pointerId);
    }
    const rect = canvas.getBoundingClientRect();
    const sx = ev.clientX - rect.left;
    const sy = ev.clientY - rect.top;

    if (state.draggingNode) {
      state.draggingNode.fx = null;
      state.draggingNode.fy = null;
      if (!state.dragMoved) {
        state.selectedIdx = state.selectedIdx === state.draggingNode.idx ? null : state.draggingNode.idx;
        renderInspector();
      }
      state.draggingNode = null;
    } else if (state.panning) {
      if (!state.dragMoved) {
        const hit = findNodeAtScreen(sx, sy);
        state.selectedIdx = hit ? hit.idx : null;
        renderInspector();
      }
      state.panning = false;
    }
    canvas.style.cursor = state.hoverIdx !== null ? "pointer" : "grab";
  }

  canvas.addEventListener("pointerup", endPointer);
  canvas.addEventListener("pointercancel", endPointer);

  canvas.addEventListener("dblclick", (ev) => {
    const rect = canvas.getBoundingClientRect();
    const hit = findNodeAtScreen(ev.clientX - rect.left, ev.clientY - rect.top);
    if (hit) {
      navigateSafeSameOrigin(hit.href);
    }
  });

  document.addEventListener("keydown", (ev) => {
    if (ev.key === "Escape") {
      if (state.settingsOpen) {
        state.settingsOpen = false;
        settingsPop.hidden = true;
      } else if (state.expanded) {
        toggleExpanded(false);
      } else if (state.selectedIdx !== null) {
        state.selectedIdx = null;
        renderInspector();
      }
    } else if ((ev.key === "f" || ev.key === "F") && document.activeElement !== searchInput && !ev.ctrlKey && !ev.metaKey) {
      toggleExpanded();
    }
  });

  function renderInspector() {
    const node = state.selectedIdx !== null ? nodeByIdx.get(state.selectedIdx) : null;
    if (!node) {
      inspector.hidden = !state.expanded;
      if (state.expanded) {
        inspector.replaceChildren(
          el("div", "eg-insp-empty", "Clique em um neurônio para inspecionar conexões, focar um projeto ou abrir a página correspondente.")
        );
      }
      return;
    }

    inspector.hidden = false;
    const head = el("div", "eg-insp-head");
    const badge = el("span", "eg-chip active");
    const dot = el("span", "eg-chip-dot");
    dot.style.background = node.color;
    badge.append(dot, document.createTextNode(node.kind));

    const closeBtn = document.createElement("button");
    closeBtn.type = "button";
    closeBtn.className = "eg-btn";
    closeBtn.textContent = "✕";
    closeBtn.title = "Fechar seleção";
    closeBtn.addEventListener("click", () => {
      state.selectedIdx = null;
      renderInspector();
    });
    head.append(badge, closeBtn);

    const titleEl = el("h3", "eg-insp-title", node.label);
    const detailEl = el("p", "eg-insp-desc", node.tooltip);
    const groupText = node.group ? ` · Grupo: ${node.group}` : "";
    const countEl = el("div", "eg-insp-meta", `${node.neighbors.size} sinapse(s) direta(s)${groupText}`);

    const openLink = document.createElement("button");
    openLink.type = "button";
    openLink.className = "eg-btn eg-btn-primary eg-insp-open";
    openLink.textContent = "Abrir página / item ↗";
    const safeUrl = safeHref(node.href);
    openLink.disabled = safeUrl === "#";
    openLink.addEventListener("click", () => {
      navigateSafeSameOrigin(node.href);
    });

    let focusGroupBtn = null;
    if (node.group && clustersList.some((c) => c.name === node.group)) {
      const isolating = state.selectedGroup === node.group;
      focusGroupBtn = document.createElement("button");
      focusGroupBtn.type = "button";
      focusGroupBtn.className = "eg-btn eg-insp-open";
      focusGroupBtn.textContent = isolating ? "Mostrar todos os projetos" : `Isolar grupo "${node.group}"`;
      focusGroupBtn.addEventListener("click", () => {
        state.selectedGroup = isolating ? "" : node.group;
        groupSelect.value = state.selectedGroup;
        updateVisibilityStats();
        applyLayout(state.layoutMode, true);
        renderInspector();
      });
    }

    const listWrap = el("div", "eg-insp-links");
    const listTitle = el("div", "eg-insp-subtitle", "Conexões diretas");
    listWrap.append(listTitle);

    const neighborNodes = Array.from(node.neighbors)
      .map((id) => nodeByIdx.get(id))
      .filter((nb) => nb && isNodeVisible(nb))
      .sort((a, b) => (a.isEphemeral === b.isEphemeral ? 0 : a.isEphemeral ? 1 : -1) || b.degree - a.degree || a.label.localeCompare(b.label));

    if (!neighborNodes.length) {
      listWrap.append(el("p", "eg-insp-desc", "Nenhuma conexão visível neste filtro."));
    } else {
      for (const nb of neighborNodes.slice(0, 40)) {
        const nbBtn = document.createElement("button");
        nbBtn.type = "button";
        nbBtn.className = "eg-insp-neighbor";
        const ndot = el("span", "eg-chip-dot");
        ndot.style.background = nb.color;
        const ntext = el("span", "eg-insp-neighbor-text", nb.label);
        const nkind = el("span", "eg-insp-neighbor-kind", nb.kind);
        nbBtn.append(ndot, ntext, nkind);
        nbBtn.addEventListener("click", () => {
          state.selectedIdx = nb.idx;
          state.camX = nb.x;
          state.camY = nb.y;
          state.zoom = Math.max(state.zoom, 1.15);
          renderInspector();
        });
        listWrap.append(nbBtn);
      }
    }

    const parts = [head, titleEl, detailEl, countEl, openLink];
    if (focusGroupBtn) parts.push(focusGroupBtn);
    parts.push(listWrap);
    inspector.replaceChildren(...parts);
  }

  // Simulação estruturada (Clusters ancorados, Neural com pontes atenuadas ou Hierarquia)
  function stepPhysics(alphaOverride) {
    if (state.paused && alphaOverride === undefined) return;
    const vis = rawNodes.filter(isNodeVisible);
    const nCount = vis.length;
    if (!nCount) return;

    const alpha = alphaOverride !== undefined ? alphaOverride : state.energy;
    if (alpha < 0.015 && !state.draggingNode) return;

    const mode = state.layoutMode;
    const rep = mode === "clusters" ? state.repulsion * 0.48 : mode === "hierarchy" ? state.repulsion * 0.16 : state.repulsion;
    const len = state.linkDist;

    // 1. Repulsão entre nós (mais leve em modos estruturados para preservar as ilhas)
    for (let i = 0; i < nCount; i++) {
      const a = vis[i];
      for (let j = i + 1; j < nCount; j++) {
        const b = vis[j];
        let dx = b.x - a.x;
        let dy = b.y - a.y;
        let d2 = dx * dx + dy * dy;
        if (d2 < 1) {
          dx = (Math.random() - 0.5) * 2;
          dy = (Math.random() - 0.5) * 2;
          d2 = dx * dx + dy * dy + 1;
        }
        const dist = Math.sqrt(d2);
        if (mode !== "neural" && dist > 320) continue;
        const minGap = nodeRadius(a) + nodeRadius(b) + (mode === "hierarchy" ? 18 : 30);
        let force = (rep / d2) * alpha;
        if (dist < minGap) {
          force += (minGap - dist) * 0.5 * alpha;
        }
        const fx = (dx / dist) * force;
        const fy = (dy / dist) * force;
        a.vx -= fx;
        a.vy -= fy;
        b.vx += fx;
        b.vy += fy;
      }
    }

    // 2. Mola sináptica (pontes compartilhadas entre grupos têm atração reduzida)
    if (mode !== "hierarchy") {
      for (const e of edges) {
        if (!isNodeVisible(e.from) || !isNodeVisible(e.to)) continue;
        const sameGroup = e.from.group && e.from.group === e.to.group;
        const isBridge = !sameGroup && (e.from.degree >= 6 || e.to.degree >= 6 || !e.from.group || !e.to.group);
        const targetLen = isBridge ? len * 1.65 : len;
        let k = 0.042 * alpha;
        if (mode === "clusters") {
          k = sameGroup ? 0.036 * alpha : 0.004 * alpha;
        } else if (isBridge) {
          k = 0.012 * alpha;
        }
        const dx = e.to.x - e.from.x;
        const dy = e.to.y - e.from.y;
        const dist = Math.max(1, Math.hypot(dx, dy));
        const stretch = dist - targetLen;
        const fx = (dx / dist) * stretch * k;
        const fy = (dy / dist) * stretch * k;
        e.from.vx += fx;
        e.from.vy += fy;
        e.to.vx -= fx;
        e.to.vy -= fy;
      }
    }

    // 3. Ancoragem estrutural (Clusters / Hierarquia) ou gravidade leve (Neural)
    const gravity = 0.014 * alpha;
    const anchorPull = mode === "hierarchy" ? 0.16 * alpha : mode === "clusters" ? 0.042 * alpha : 0;
    for (const n of vis) {
      if (n.fx !== null && n.fy !== null) {
        n.x = n.fx;
        n.y = n.fy;
        n.vx = 0;
        n.vy = 0;
        continue;
      }
      if (anchorPull > 0) {
        n.vx += (n.anchorX - n.x) * anchorPull;
        n.vy += (n.anchorY - n.y) * anchorPull;
      } else {
        n.vx -= n.x * gravity;
        n.vy -= n.y * gravity;
      }
      n.vx *= 0.82;
      n.vy *= 0.82;
      const maxVel = 16;
      const vMag = Math.hypot(n.vx, n.vy);
      if (vMag > maxVel) {
        n.vx = (n.vx / vMag) * maxVel;
        n.vy = (n.vy / vMag) * maxVel;
      }
      n.x += n.vx;
      n.y += n.vy;
    }

    if (alphaOverride === undefined) {
      state.energy = Math.max(0.06, state.energy * 0.99);
    }
  }

  function boxesOverlap(a, b) {
    return !(a.x2 < b.x1 || a.x1 > b.x2 || a.y2 < b.y1 || a.y1 > b.y2);
  }

  function boxHitsCircle(box, cx, cy, r) {
    const closestX = Math.max(box.x1, Math.min(cx, box.x2));
    const closestY = Math.max(box.y1, Math.min(cy, box.y2));
    const dx = cx - closestX;
    const dy = cy - closestY;
    return dx * dx + dy * dy < r * r;
  }

  function draw() {
    const ctx = canvas.getContext("2d");
    if (!ctx) return;
    const dark = isDarkMode();

    ctx.save();
    ctx.scale(state.dpr, state.dpr);

    // Fundo limpo estilo Obsidian
    if (dark) {
      const bg = ctx.createRadialGradient(
        state.width * 0.5,
        state.height * 0.45,
        40,
        state.width * 0.5,
        state.height * 0.5,
        Math.max(state.width, state.height) * 0.78
      );
      bg.addColorStop(0, "#10182b");
      bg.addColorStop(1, "#070a12");
      ctx.fillStyle = bg;
    } else {
      const bg = ctx.createRadialGradient(
        state.width * 0.5,
        state.height * 0.45,
        40,
        state.width * 0.5,
        state.height * 0.5,
        Math.max(state.width, state.height) * 0.78
      );
      bg.addColorStop(0, "#ffffff");
      bg.addColorStop(1, "#eef2f8");
      ctx.fillStyle = bg;
    }
    ctx.fillRect(0, 0, state.width, state.height);

    drawDotGrid(ctx, dark);

    const focusIdx = state.hoverIdx !== null ? state.hoverIdx : state.selectedIdx;
    const focusNode = focusIdx !== null ? nodeByIdx.get(focusIdx) : null;
    const hasSearch = Boolean(state.query);
    const visibleNodes = rawNodes.filter(isNodeVisible);

    // 0. Halos de agrupamento (Clusters ou Colunas Hierárquicas)
    if (state.layoutMode === "clusters" && clustersList.length >= 2) {
      drawClusterHalos(ctx, dark, focusNode);
      drawBridgeBands(ctx, dark, focusNode);
    } else if (state.layoutMode === "hierarchy" && state.hierarchyCols.length) {
      drawHierarchyHeaders(ctx, dark);
    }

    // 1. Arestas / Sinapses
    for (const e of edges) {
      if (!isNodeVisible(e.from) || !isNodeVisible(e.to)) continue;
      const p1 = worldToScreen(e.from.x, e.from.y);
      const p2 = worldToScreen(e.to.x, e.to.y);

      const connectedToFocus =
        focusNode && (e.from.idx === focusNode.idx || e.to.idx === focusNode.idx);
      const queryMatch =
        !hasSearch || matchesQuery(e.from) || matchesQuery(e.to);
      const sameGroup = e.from.group && e.from.group === e.to.group;

      let alpha = sameGroup ? (dark ? 0.28 : 0.24) : (dark ? 0.11 : 0.10);
      let width = sameGroup ? 1.2 : 0.9;
      if (focusNode) {
        alpha = connectedToFocus ? 0.88 : 0.04;
        width = connectedToFocus ? 2.1 : 0.85;
      } else if (hasSearch) {
        alpha = queryMatch ? 0.65 : 0.05;
        width = queryMatch ? 1.8 : 0.85;
      }

      ctx.beginPath();
      const mx = (p1.x + p2.x) * 0.5;
      const my = (p1.y + p2.y) * 0.5;
      const curveFactor = state.layoutMode === "hierarchy" ? 0.02 : 0.055;
      const nx = -(p2.y - p1.y) * curveFactor;
      const ny = (p2.x - p1.x) * curveFactor;
      ctx.moveTo(p1.x, p1.y);
      ctx.quadraticCurveTo(mx + nx, my + ny, p2.x, p2.y);

      if (connectedToFocus && focusNode) {
        const grad = ctx.createLinearGradient(p1.x, p1.y, p2.x, p2.y);
        grad.addColorStop(0, e.from.color);
        grad.addColorStop(1, e.to.color);
        ctx.strokeStyle = grad;
        ctx.globalAlpha = alpha;
        ctx.lineWidth = width;
        ctx.stroke();

        // Impulso sináptico percorrendo a ligação ativa
        const t = (state.pulsePhase + ((e.from.idx + e.to.idx) % 7) * 0.14) % 1;
        const it = 1 - t;
        const px = it * it * p1.x + 2 * it * t * (mx + nx) + t * t * p2.x;
        const py = it * it * p1.y + 2 * it * t * (my + ny) + t * t * p2.y;
        ctx.beginPath();
        ctx.arc(px, py, 2.3, 0, Math.PI * 2);
        ctx.fillStyle = dark ? "#e2e8f0" : "#1e293b";
        ctx.globalAlpha = 0.88;
        ctx.fill();
      } else {
        ctx.strokeStyle = dark ? "#94a3b8" : "#64748b";
        ctx.globalAlpha = alpha;
        ctx.lineWidth = width;
        ctx.stroke();
      }
    }

    ctx.globalAlpha = 1;

    // 2. Neurônios (Nós)
    const screenCircles = [];
    for (const n of visibleNodes) {
      const p = worldToScreen(n.x, n.y);
      const r = nodeRadius(n) * Math.min(1.45, Math.max(0.65, Math.sqrt(state.zoom)));
      screenCircles.push({ idx: n.idx, x: p.x, y: p.y, r: r + 3 });

      const isFocused = focusNode && n.idx === focusNode.idx;
      const isNeighbor = focusNode && focusNode.neighbors.has(n.idx);
      const isQueryHit = hasSearch && matchesQuery(n);

      let nodeAlpha = 1.0;
      if (focusNode && !isFocused && !isNeighbor) nodeAlpha = 0.14;
      else if (hasSearch && !isQueryHit && (!focusNode || (!isFocused && !isNeighbor))) nodeAlpha = 0.14;

      ctx.globalAlpha = nodeAlpha;

      // Halo neural apenas em foco, busca ou hubs principais
      if (isFocused || isNeighbor || isQueryHit || (n.isHub && n.degree >= 3)) {
        const haloR = r * (isFocused ? 2.7 : 1.9);
        const glow = ctx.createRadialGradient(p.x, p.y, r * 0.25, p.x, p.y, haloR);
        glow.addColorStop(0, n.color);
        glow.addColorStop(1, "rgba(0,0,0,0)");
        ctx.save();
        ctx.globalAlpha = nodeAlpha * (isFocused ? 0.45 : 0.18);
        ctx.fillStyle = glow;
        ctx.beginPath();
        ctx.arc(p.x, p.y, haloR, 0, Math.PI * 2);
        ctx.fill();
        ctx.restore();
      }

      ctx.beginPath();
      ctx.arc(p.x, p.y, r, 0, Math.PI * 2);
      ctx.fillStyle = n.color;
      ctx.fill();

      ctx.lineWidth = isFocused ? 2.5 : 1.3;
      ctx.strokeStyle = isFocused
        ? (dark ? "#ffffff" : "#0f172a")
        : (dark ? "rgba(15,23,42,0.9)" : "rgba(255,255,255,0.95)");
      ctx.stroke();
    }

    // 3. Rótulos inteligentes com anti-colisão contra rótulos E outros nós
    const labelPriority = visibleNodes.slice().sort((a, b) => {
      const score = (node) => {
        if (focusNode && node.idx === focusNode.idx) return 10000;
        if (hasSearch && matchesQuery(node)) return 5000 + node.degree;
        if (focusNode && focusNode.neighbors.has(node.idx)) return 3000 + node.degree;
        let base = node.degree * 10;
        if (node.kind === "LLM" || node.kind === "Agente" || node.kind === "Projeto" || node.kind === "Chat") base += 90;
        else if (node.kind === "Memória") base += 65;
        else if (!node.isEphemeral) base += 35;
        return base;
      };
      return score(b) - score(a);
    });

    const placedBoxes = [];
    const maxLabels = state.showAllLabels
      ? labelPriority.length
      : state.expanded
        ? 85
        : Math.max(14, Math.floor(32 * Math.max(0.75, state.zoom)));

    const fontPx = state.expanded ? 12 : 11;
    ctx.font = `600 ${fontPx}px ui-sans-serif, system-ui, -apple-system, sans-serif`;
    ctx.textBaseline = "middle";

    let drawnLabels = 0;
    for (const n of labelPriority) {
      if (drawnLabels >= maxLabels) break;
      const isFocused = focusNode && n.idx === focusNode.idx;
      const isNeighbor = focusNode && focusNode.neighbors.has(n.idx);
      const isQueryHit = hasSearch && matchesQuery(n);

      // No modo Clusters, os títulos das ilhas já identificam os nós Memória quando distante
      if (
        !state.showAllLabels &&
        !isFocused &&
        !isNeighbor &&
        !isQueryHit &&
        state.layoutMode === "clusters" &&
        n.kind === "Memória" &&
        state.zoom < 0.72
      ) {
        continue;
      }
      if (!state.showAllLabels && !isFocused && !isNeighbor && !isQueryHit && state.zoom < 0.55 && n.isEphemeral) {
        continue;
      }

      let labelAlpha = 0.94;
      if (focusNode && !isFocused && !isNeighbor) labelAlpha = 0.12;
      else if (hasSearch && !isQueryHit && !isFocused && !isNeighbor) labelAlpha = 0.12;

      const p = worldToScreen(n.x, n.y);
      const r = nodeRadius(n) * Math.min(1.45, Math.max(0.65, Math.sqrt(state.zoom)));
      if (p.x < -80 || p.x > state.width + 80 || p.y < -40 || p.y > state.height + 40) continue;

      const text = n.label;
      const textW = ctx.measureText(text).width;
      const padX = 6;
      const boxW = textW + padX * 2;
      const boxH = fontPx + 7;

      // Testa 4 posições ao redor do nó para evitar cobrir outros nós ou rótulos
      const candidates = [
        { bx: p.x - boxW / 2, by: p.y + r + 5 },
        { bx: p.x - boxW / 2, by: p.y - r - boxH - 5 },
        { bx: p.x + r + 6, by: p.y - boxH / 2 },
        { bx: p.x - r - boxW - 6, by: p.y - boxH / 2 },
      ];

      let chosen = null;
      for (const cand of candidates) {
        const rect = { x1: cand.bx - 2, y1: cand.by - 2, x2: cand.bx + boxW + 2, y2: cand.by + boxH + 2 };
        if (isFocused) {
          chosen = { ...cand, rect };
          break;
        }
        const hitsLabel = placedBoxes.some((prev) => boxesOverlap(rect, prev));
        if (hitsLabel) continue;
        const hitsNode = screenCircles.some((c) => c.idx !== n.idx && boxHitsCircle(rect, c.x, c.y, c.r));
        if (!hitsNode) {
          chosen = { ...cand, rect };
          break;
        }
      }

      if (!chosen) continue;
      placedBoxes.push(chosen.rect);
      drawnLabels += 1;

      ctx.save();
      ctx.globalAlpha = labelAlpha;
      roundRect(ctx, chosen.bx, chosen.by, boxW, boxH, 5);
      ctx.fillStyle = dark ? "rgba(9, 13, 22, 0.86)" : "rgba(255, 255, 255, 0.92)";
      ctx.fill();
      if (isFocused || isQueryHit) {
        ctx.strokeStyle = n.color;
        ctx.lineWidth = 1;
        ctx.stroke();
      }
      ctx.fillStyle = dark ? "#e2e8f0" : "#0f172a";
      ctx.fillText(text, chosen.bx + padX, chosen.by + boxH / 2 + 0.5);
      ctx.restore();
    }

    ctx.restore();
  }

  function drawClusterHalos(ctx, dark, focusNode) {
    ctx.save();
    for (const cl of clustersList) {
      const visInCl = cl.nodes.filter(isNodeVisible);
      if (!visInCl.length) continue;
      let sumX = 0, sumY = 0;
      for (const n of visInCl) {
        sumX += n.x;
        sumY += n.y;
      }
      const wx = sumX / visInCl.length;
      const wy = sumY / visInCl.length;
      let maxDist = 52;
      for (const n of visInCl) {
        maxDist = Math.max(maxDist, Math.hypot(n.x - wx, n.y - wy) + 34);
      }

      const center = worldToScreen(wx, wy);
      const radScreen = maxDist * state.zoom;
      if (
        center.x + radScreen < -40 ||
        center.x - radScreen > state.width + 40 ||
        center.y + radScreen < -40 ||
        center.y - radScreen > state.height + 40
      ) {
        continue;
      }

      const isFocusCluster = focusNode && focusNode.group === cl.name;
      const dimmed = focusNode && !isFocusCluster && !visInCl.some((n) => focusNode.neighbors.has(n.idx));

      ctx.save();
      ctx.globalAlpha = dimmed ? 0.25 : 1;
      ctx.beginPath();
      ctx.arc(center.x, center.y, radScreen, 0, Math.PI * 2);
      ctx.fillStyle = isFocusCluster
        ? (dark ? "rgba(37, 99, 235, 0.08)" : "rgba(37, 99, 235, 0.06)")
        : (dark ? "rgba(148, 163, 184, 0.035)" : "rgba(15, 23, 42, 0.025)");
      ctx.fill();
      ctx.setLineDash([5, 5]);
      ctx.lineWidth = isFocusCluster ? 1.5 : 1;
      ctx.strokeStyle = isFocusCluster
        ? "rgba(59, 130, 246, 0.55)"
        : (dark ? "rgba(148, 163, 184, 0.18)" : "rgba(100, 116, 139, 0.20)");
      ctx.stroke();
      ctx.setLineDash([]);

      // Rótulo do cluster acima da ilha
      const title = `${cl.name} (${visInCl.length})`;
      ctx.font = "700 11px ui-sans-serif, system-ui, -apple-system, sans-serif";
      const tw = ctx.measureText(title).width;
      const bx = center.x - (tw + 14) / 2;
      const by = center.y - radScreen - 11;
      roundRect(ctx, bx, by, tw + 14, 20, 999);
      ctx.fillStyle = dark ? "rgba(15, 23, 42, 0.90)" : "rgba(255, 255, 255, 0.92)";
      ctx.fill();
      ctx.strokeStyle = isFocusCluster
        ? "rgba(59, 130, 246, 0.65)"
        : (dark ? "rgba(148, 163, 184, 0.28)" : "rgba(148, 163, 184, 0.45)");
      ctx.lineWidth = 1;
      ctx.stroke();
      ctx.fillStyle = dark ? "#cbd5e1" : "#334155";
      ctx.textBaseline = "middle";
      ctx.fillText(title, bx + 7, by + 10.5);
      ctx.restore();
    }
    ctx.restore();
  }

  function drawBridgeBands(ctx, dark, focusNode) {
    if (!state.bridgeBands.length) return;
    ctx.save();
    for (const band of state.bridgeBands) {
      const vis = band.nodes.filter(isNodeVisible);
      if (!vis.length) continue;
      let minX = Infinity, maxX = -Infinity, minY = Infinity, maxY = -Infinity;
      for (const n of vis) {
        const p = worldToScreen(n.x, n.y);
        const r = nodeRadius(n) * Math.min(1.45, Math.max(0.65, Math.sqrt(state.zoom)));
        minX = Math.min(minX, p.x - r);
        maxX = Math.max(maxX, p.x + r);
        minY = Math.min(minY, p.y - r);
        maxY = Math.max(maxY, p.y + r);
      }
      const padX = 28;
      const padY = 18;
      const bx = minX - padX;
      const by = minY - padY;
      const bw = Math.max(110, maxX - minX + padX * 2);
      const bh = maxY - minY + padY * 2;
      if (bx + bw < -40 || bx > state.width + 40 || by + bh < -40 || by > state.height + 40) continue;

      const hasFocus = focusNode && vis.some((n) => n.idx === focusNode.idx || focusNode.neighbors.has(n.idx));
      ctx.save();
      ctx.globalAlpha = focusNode && !hasFocus ? 0.3 : 1;
      roundRect(ctx, bx, by, bw, bh, 18);
      ctx.fillStyle = dark ? "rgba(15, 23, 42, 0.32)" : "rgba(248, 250, 252, 0.55)";
      ctx.fill();
      ctx.setLineDash([4, 4]);
      ctx.lineWidth = 1;
      ctx.strokeStyle = band.color === "#eab308"
        ? "rgba(234, 179, 8, 0.38)"
        : band.color === "#10b981"
          ? "rgba(16, 185, 129, 0.38)"
          : "rgba(148, 163, 184, 0.30)";
      ctx.stroke();
      ctx.setLineDash([]);

      ctx.font = "700 10.5px ui-sans-serif, system-ui, -apple-system, sans-serif";
      const tw = ctx.measureText(band.title).width;
      const pillX = bx + bw / 2 - (tw + 16) / 2;
      const pillY = by - 10;
      roundRect(ctx, pillX, pillY, tw + 16, 18, 999);
      ctx.fillStyle = dark ? "rgba(15, 23, 42, 0.94)" : "rgba(255, 255, 255, 0.95)";
      ctx.fill();
      ctx.strokeStyle = band.color === "#eab308"
        ? "rgba(234, 179, 8, 0.55)"
        : band.color === "#10b981"
          ? "rgba(16, 185, 129, 0.55)"
          : "rgba(148, 163, 184, 0.45)";
      ctx.stroke();
      ctx.fillStyle = dark ? "#e2e8f0" : "#1e293b";
      ctx.textBaseline = "middle";
      ctx.fillText(band.title, pillX + 8, pillY + 9.5);
      ctx.restore();
    }
    ctx.restore();
  }

  function drawHierarchyHeaders(ctx, dark) {
    ctx.save();
    ctx.font = "700 11.5px ui-sans-serif, system-ui, -apple-system, sans-serif";
    ctx.textBaseline = "middle";
    for (const col of state.hierarchyCols) {
      const p = worldToScreen(col.x, col.topY);
      const tw = ctx.measureText(col.title).width;
      const bx = p.x - (tw + 16) / 2;
      const by = p.y - 11;
      roundRect(ctx, bx, by, tw + 16, 22, 6);
      ctx.fillStyle = dark ? "rgba(30, 41, 59, 0.85)" : "rgba(241, 245, 249, 0.92)";
      ctx.fill();
      ctx.strokeStyle = dark ? "rgba(148, 163, 184, 0.25)" : "rgba(148, 163, 184, 0.45)";
      ctx.lineWidth = 1;
      ctx.stroke();
      ctx.fillStyle = dark ? "#e2e8f0" : "#1e293b";
      ctx.fillText(col.title, bx + 8, by + 11.5);
    }
    ctx.restore();
  }

  function drawDotGrid(ctx, dark) {
    const step = 36 * Math.min(2, Math.max(0.5, state.zoom));
    const offsetX = ((-state.camX * state.zoom + state.width / 2) % step + step) % step;
    const offsetY = ((-state.camY * state.zoom + state.height / 2) % step + step) % step;
    ctx.fillStyle = dark ? "rgba(148, 163, 184, 0.13)" : "rgba(100, 116, 139, 0.15)";
    for (let x = offsetX; x < state.width; x += step) {
      for (let y = offsetY; y < state.height; y += step) {
        ctx.fillRect(x, y, 1.3, 1.3);
      }
    }
  }

  function roundRect(ctx, x, y, w, h, r) {
    const radius = Math.min(r, w / 2, h / 2);
    ctx.beginPath();
    ctx.moveTo(x + radius, y);
    ctx.arcTo(x + w, y, x + w, y + h, radius);
    ctx.arcTo(x + w, y + h, x, y + h, radius);
    ctx.arcTo(x, y + h, x, y, radius);
    ctx.arcTo(x, y, x + w, y, radius);
    ctx.closePath();
  }

  function loop() {
    state.pulsePhase = (state.pulsePhase + 0.012) % 1;
    stepPhysics();
    draw();
    state.rafId = requestAnimationFrame(loop);
  }

  // Pré-estabiliza o layout estruturado antes do primeiro quadro
  resizeCanvas();
  applyLayout(state.layoutMode, true);
  updateVisibilityStats();
  btnEssential.classList.toggle("eg-btn-active", state.essentialOnly);
  loop();

  if (typeof ResizeObserver === "function") {
    const ro = new ResizeObserver(() => resizeCanvas());
    ro.observe(canvasWrap);
  } else {
    window.addEventListener("resize", resizeCanvas);
  }

  function el(tag, className, text) {
    const node = document.createElement(tag);
    if (className) node.className = className;
    if (text !== undefined) node.textContent = text;
    return node;
  }

  function toolBtn(text, title, onClick) {
    const b = document.createElement("button");
    b.type = "button";
    b.className = "eg-btn";
    b.textContent = text;
    b.title = title;
    b.addEventListener("click", onClick);
    return b;
  }

  function makeSlider(label, min, max, step, val, onInput) {
    const row = el("label", "eg-setting-row");
    const top = el("div", "eg-setting-top");
    const spanL = el("span", "", label);
    const spanV = el("span", "eg-setting-val", String(val));
    top.append(spanL, spanV);
    const inp = document.createElement("input");
    inp.type = "range";
    inp.min = String(min);
    inp.max = String(max);
    inp.step = String(step);
    inp.value = String(val);
    inp.addEventListener("input", () => {
      const num = Number.parseFloat(inp.value);
      spanV.textContent = String(num);
      onInput(num);
    });
    row.append(top, inp);
    return row;
  }

  function makeToggle(label, checked, onChange) {
    const row = el("label", "eg-setting-check");
    const cb = document.createElement("input");
    cb.type = "checkbox";
    cb.checked = checked;
    cb.addEventListener("change", () => onChange(cb.checked));
    row.append(cb, el("span", "", label));
    return row;
  }

  function injectStyles() {
    if (document.getElementById("estacao-grafo-styles")) return;
    const style = document.createElement("style");
    style.id = "estacao-grafo-styles";
    style.textContent = `
      body.eg-lock-scroll { overflow: hidden !important; }
      .eg-shell { display: flex; flex-direction: column; gap: 10px; }
      .eg-shell.eg-expanded {
        position: fixed; inset: 0; z-index: 90; padding: 14px 18px;
        background: var(--dash-bg, #090d16); height: 100vh; width: 100vw;
      }
      .eg-toolbar { display: flex; flex-wrap: wrap; align-items: center; justify-content: space-between; gap: 8px; }
      .eg-tools-group { display: flex; flex-wrap: wrap; align-items: center; gap: 6px; }
      .eg-search, .eg-select {
        padding: 6px 10px; border-radius: 8px; font-size: 12.5px;
        border: 1px solid rgba(148,163,184,0.35); background: transparent; color: inherit;
      }
      .eg-search { min-width: 170px; }
      .eg-select { max-width: 210px; cursor: pointer; }
      .eg-select option { background: #0f172a; color: #f8fafc; }
      html:not(.dark) .eg-select option { background: #ffffff; color: #0f172a; }
      .eg-stats { font-size: 12px; opacity: 0.72; padding: 0 4px; }
      .eg-btn {
        display: inline-flex; align-items: center; gap: 5px; padding: 6px 10px; border-radius: 8px;
        border: 1px solid rgba(148,163,184,0.32); background: rgba(148,163,184,0.08);
        color: inherit; font-size: 12px; font-weight: 600; cursor: pointer; text-decoration: none;
      }
      .eg-btn:hover { background: rgba(148,163,184,0.18); }
      .eg-btn-active {
        border-color: #3b82f6; background: rgba(59,130,246,0.18); color: #60a5fa;
      }
      html:not(.dark) .eg-btn-active { color: #1d4ed8; background: rgba(59,130,246,0.12); }
      .eg-btn-primary {
        background: #2563eb; border-color: #2563eb; color: #ffffff;
      }
      .eg-btn-primary:hover { background: #1d4ed8; }
      .eg-legend { display: flex; flex-wrap: wrap; gap: 6px; }
      .eg-chip {
        display: inline-flex; align-items: center; gap: 6px; padding: 4px 10px; border-radius: 999px;
        border: 1px solid rgba(148,163,184,0.3); font-size: 12px; cursor: pointer; opacity: 0.42;
        background: transparent; color: inherit; transition: opacity .15s, border-color .15s;
      }
      .eg-chip.active { opacity: 1; border-color: rgba(148,163,184,0.55); background: rgba(148,163,184,0.09); }
      .eg-chip-dot { width: 9px; height: 9px; border-radius: 999px; display: inline-block; flex-shrink: 0; }
      .eg-stage-wrap {
        display: grid; grid-template-columns: minmax(0, 1fr) auto; gap: 12px;
        height: clamp(500px, 64vh, 680px); min-height: 460px; align-items: stretch;
      }
      .eg-expanded .eg-stage-wrap { flex: 1; min-height: 0; height: 100%; }
      .eg-canvas-wrap {
        position: relative; height: 100%; min-height: 460px; border-radius: 12px; overflow: hidden;
        border: 1px solid rgba(148,163,184,0.25); background: #070a12;
      }
      html:not(.dark) .eg-canvas-wrap { background: #eef2f8; }
      .eg-expanded .eg-canvas-wrap { min-height: 0; height: 100%; }
      .eg-canvas { position: absolute; inset: 0; display: block; width: 100%; height: 100%; touch-action: none; }
      .eg-hint {
        position: absolute; left: 12px; bottom: 10px; padding: 4px 10px; border-radius: 999px;
        font-size: 11px; pointer-events: none; background: rgba(15,23,42,0.68); color: #cbd5e1;
      }
      .eg-settings {
        position: absolute; top: 10px; right: 10px; width: 240px; padding: 12px; border-radius: 10px;
        border: 1px solid rgba(148,163,184,0.3); background: rgba(15,23,42,0.92); color: #f1f5f9;
        display: flex; flex-direction: column; gap: 10px; z-index: 5; backdrop-filter: blur(8px);
      }
      .eg-settings[hidden] { display: none; }
      .eg-setting-row { display: flex; flex-direction: column; gap: 4px; font-size: 12px; }
      .eg-setting-top { display: flex; justify-content: space-between; opacity: 0.9; }
      .eg-setting-val { font-variant-numeric: tabular-nums; opacity: 0.75; }
      .eg-setting-check { display: flex; align-items: center; gap: 8px; font-size: 12px; cursor: pointer; }
      .eg-inspector {
        width: 280px; border-radius: 12px; border: 1px solid rgba(148,163,184,0.28);
        padding: 14px; display: flex; flex-direction: column; gap: 10px; overflow-y: auto; max-height: 600px;
        background: rgba(148,163,184,0.06);
      }
      .eg-expanded .eg-inspector { max-height: none; width: 320px; }
      .eg-inspector[hidden] { display: none; }
      .eg-insp-head { display: flex; align-items: center; justify-content: space-between; gap: 8px; }
      .eg-insp-title { font-size: 15px; font-weight: 700; line-height: 1.3; margin: 0; word-break: break-word; }
      .eg-insp-desc { font-size: 12.5px; opacity: 0.78; margin: 0; line-height: 1.4; word-break: break-word; }
      .eg-insp-meta { font-size: 12px; font-weight: 600; opacity: 0.85; }
      .eg-insp-open { justify-content: center; }
      .eg-insp-subtitle { font-size: 11px; text-transform: uppercase; letter-spacing: .04em; opacity: 0.65; font-weight: 700; margin-top: 4px; }
      .eg-insp-links { display: flex; flex-direction: column; gap: 5px; }
      .eg-insp-neighbor {
        display: flex; align-items: center; gap: 7px; padding: 6px 8px; border-radius: 8px; text-align: left;
        border: 1px solid rgba(148,163,184,0.22); background: transparent; color: inherit; cursor: pointer; font-size: 12.5px;
      }
      .eg-insp-neighbor:hover { border-color: #3b82f6; background: rgba(59,130,246,0.1); }
      .eg-insp-neighbor-text { flex: 1; min-width: 0; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
      .eg-insp-neighbor-kind { font-size: 11px; opacity: 0.6; flex-shrink: 0; }
      .eg-insp-empty { font-size: 13px; opacity: 0.72; line-height: 1.5; }
      @media (max-width: 820px) {
        .eg-stage-wrap { grid-template-columns: 1fr; height: auto; }
        .eg-expanded .eg-stage-wrap { height: 100%; }
        .eg-canvas-wrap { height: 420px; min-height: 360px; }
        .eg-expanded .eg-canvas-wrap { height: 100%; min-height: 220px; }
        .eg-inspector, .eg-expanded .eg-inspector { width: 100%; max-height: 240px; }
      }
    `;
    document.head.append(style);
  }
})();
