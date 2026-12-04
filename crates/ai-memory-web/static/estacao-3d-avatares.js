// Modelos 3D estilizados de Robôs (10 modelos distintos com tela facial interativa de reações!)
// Cada robô possui visor LED no rosto que exibe expressões dinâmicas: feliz, raiva, pensando, surpreso, triste, curioso, café, dormindo e falando.

const ROBOT_ORDER = [
  "atlas", "volt", "nova", "rex", "luna",
  "cypher", "solaris", "echo", "brio", "zen"
];

const LEGACY_BREED_TO_ROBOT = {
  caramelo: "atlas",
  salsicha: "brio",
  bulldog: "rex",
  shiitsu: "zen",
  poodle: "luna",
  husky: "echo",
  golden: "solaris",
  dalmata: "nova",
  corgi: "volt",
  shiba: "cypher"
};

const ROBOT_STYLES = {
  atlas:   { body: "#d6dde6", trim: "#38bdf8", joint: "#334155", visor: "#0b1320", led: "#38bdf8", antenna: "single",  headShape: "rounded" },
  volt:    { body: "#facc15", trim: "#1e293b", joint: "#3f3f46", visor: "#111318", led: "#fde047", antenna: "twin",    headShape: "boxy"    },
  nova:    { body: "#f1f5f9", trim: "#8b5cf6", joint: "#3b3654", visor: "#120d24", led: "#a78bfa", antenna: "halo",    headShape: "sleek"   },
  rex:     { body: "#dc2626", trim: "#1f2937", joint: "#27272a", visor: "#180b0e", led: "#f87171", antenna: "horns",   headShape: "heavy"   },
  luna:    { body: "#fbcfe8", trim: "#ec4899", joint: "#4a3545", visor: "#190e18", led: "#f472b6", antenna: "ears",    headShape: "rounded" },
  cypher:  { body: "#1e293b", trim: "#10b981", joint: "#0f172a", visor: "#061512", led: "#34d399", antenna: "radar",   headShape: "boxy"    },
  solaris: { body: "#f5c563", trim: "#b45309", joint: "#453322", visor: "#1a1207", led: "#fbbf24", antenna: "crown",   headShape: "rounded" },
  echo:    { body: "#cbd5e1", trim: "#0284c7", joint: "#475569", visor: "#0a1520", led: "#60a5fa", antenna: "twin",    headShape: "retro"   },
  brio:    { body: "#fb923c", trim: "#334155", joint: "#3f3f46", visor: "#19110a", led: "#fdba74", antenna: "single",  headShape: "compact" },
  zen:     { body: "#99f6e4", trim: "#0f766e", joint: "#334e4d", visor: "#071817", led: "#2dd4bf", antenna: "fin",     headShape: "dome"    }
};

export const REACOES_ROBO = [
  { id: "neutro",   nome: "Neutro",   icone: "🙂" },
  { id: "feliz",    nome: "Feliz",    icone: "😄" },
  { id: "raiva",    nome: "Raiva",    icone: "😠" },
  { id: "surpreso", nome: "Surpreso", icone: "😮" },
  { id: "pensando", nome: "Pensando", icone: "🤔" },
  { id: "curioso",  nome: "Curioso",  icone: "🧐" },
  { id: "triste",   nome: "Triste",   icone: "😢" }
];

export function normalizarModeloRobo(id) {
  var key = String(id || "").trim().toLowerCase();
  if (ROBOT_ORDER.indexOf(key) >= 0) return key;
  if (LEGACY_BREED_TO_ROBOT[key]) return LEGACY_BREED_TO_ROBOT[key];
  return "atlas";
}

export function detectarEmocaoTexto(texto, funcao) {
  var t = String(texto || "").toLowerCase().normalize("NFD").replace(/[\u0300-\u036f]/g, "");
  if (!t.trim()) return "neutro";

  var angryRe = /\b(discordo|errado|erro critico|absurdo|raiva|inaceitavel|pessimo|horrivel|jamais|falha grave|perigo|bloqueado|risco alto|contra|recuso|proibido|impossivel)\b|😠|😡|🤬|!!+/i;
  var happyRe = /\b(otimo|excelente|perfeito|parabens|concordo|sensacional|incrivel|feliz|alegre|sucesso|aprovado|adorei|maravilha|brilhante|legal|resolvido|concluido|haha|rsrs)\b|😄|😊|🎉|❤️|✨/i;
  var surpriseRe = /\b(uau|nossa|caramba|inesperado|surpresa|espantoso|chocante|serio\?|como assim)\b|\?!|!\?|😮|🤯|😲/i;
  var sadRe = /\b(infelizmente|pena|triste|desculpe|lamentavel|sinto muito|fracasso|perdemos|dificil|cansado)\b|😢|😞|😔/i;
  var curiousRe = /\b(sera|por que|duvida|hipotese|talvez|investigar|analisar|questiono|pergunta|curioso)\b|\?/i;

  if (angryRe.test(t)) return "raiva";
  if (surpriseRe.test(t)) return "surpreso";
  if (sadRe.test(t)) return "triste";
  if (happyRe.test(t)) return "feliz";
  if (curiousRe.test(t)) return "curioso";

  var fn = String(funcao || "").toLowerCase();
  if (fn === "otimista" || fn === "contador_historias") return "feliz";
  if (fn === "cetico" || fn === "advogado_diabo") return "curioso";
  return "neutro";
}

function createFaceScreenController(T, defaultLedColor, visorBg) {
  var cv = document.createElement("canvas");
  cv.width = 256;
  cv.height = 160;
  var ctx = cv.getContext("2d");
  var tex = new T.CanvasTexture(cv);
  if (T.SRGBColorSpace) tex.colorSpace = T.SRGBColorSpace;

  var lastKey = "";

  function drawScanlines() {
    ctx.fillStyle = "rgba(255,255,255,0.035)";
    for (var y = 0; y < 160; y += 6) {
      ctx.fillRect(0, y, 256, 2);
    }
  }

  function render(expr, opts) {
    opts = opts || {};
    var blink = Boolean(opts.blink);
    var talkLevel = opts.talking ? Math.round((opts.talkLevel || 0) * 4) : 0;
    var animStep = Math.floor((opts.phase || 0) * 6) % 6;
    var key = expr + "|" + (blink ? 1 : 0) + "|" + talkLevel + "|" +
      (expr === "pensando" || expr === "raiva" || expr === "dormindo" || expr === "feliz" ? animStep : 0);
    if (key === lastKey) return;
    lastKey = key;

    // Cor do LED conforme a emoção
    var accent = defaultLedColor || "#38bdf8";
    var bg = visorBg || "#0b1320";
    if (expr === "raiva") { accent = "#ff4545"; bg = "#1c080a"; }
    else if (expr === "feliz") { accent = "#34d399"; bg = "#071a14"; }
    else if (expr === "pensando") { accent = "#fbbf24"; bg = "#1a1306"; }
    else if (expr === "surpreso") { accent = "#38bdf8"; bg = "#071624"; }
    else if (expr === "triste") { accent = "#60a5fa"; bg = "#081224"; }
    else if (expr === "curioso") { accent = "#c084fc"; bg = "#140b24"; }
    else if (expr === "cafe") { accent = "#fb923c"; bg = "#1c1007"; }
    else if (expr === "dormindo") { accent = "#64748b"; bg = "#070b12"; }

    // Fundo da tela
    ctx.fillStyle = bg;
    ctx.fillRect(0, 0, 256, 160);

    // Brilho suave radial ao centro
    var grad = ctx.createRadialGradient(128, 76, 12, 128, 76, 126);
    grad.addColorStop(0, accent + "28");
    grad.addColorStop(1, "rgba(0,0,0,0)");
    ctx.fillStyle = grad;
    ctx.fillRect(0, 0, 256, 160);

    // Borda interna sutil
    ctx.strokeStyle = accent + "55";
    ctx.lineWidth = 4;
    ctx.strokeRect(8, 8, 240, 144);

    ctx.save();
    ctx.strokeStyle = accent;
    ctx.fillStyle = accent;
    ctx.shadowColor = accent;
    ctx.shadowBlur = 14;
    ctx.lineCap = "round";
    ctx.lineJoin = "round";

    // ---------------- OLHOS ----------------
    if (expr === "dormindo") {
      ctx.lineWidth = 7;
      ctx.beginPath();
      ctx.moveTo(56, 74); ctx.lineTo(100, 74);
      ctx.moveTo(156, 74); ctx.lineTo(200, 74);
      ctx.stroke();

      ctx.shadowBlur = 8;
      ctx.font = "700 22px monospace";
      ctx.fillText("Z", 198, 44 - (animStep % 3) * 3);
      ctx.font = "700 15px monospace";
      ctx.fillText("z", 218, 30 - (animStep % 3) * 2);
    } else if (expr === "feliz") {
      // Olhos em arco ^ ^
      ctx.lineWidth = 9;
      ctx.beginPath();
      ctx.arc(78, 78, 22, Math.PI * 1.12, Math.PI * 1.88);
      ctx.stroke();
      ctx.beginPath();
      ctx.arc(178, 78, 22, Math.PI * 1.12, Math.PI * 1.88);
      ctx.stroke();

      // Bochechas rosadas LED
      ctx.save();
      ctx.fillStyle = "#f472b6";
      ctx.shadowColor = "#f472b6";
      ctx.globalAlpha = 0.65;
      ctx.beginPath(); ctx.ellipse(46, 98, 12, 6, 0, 0, Math.PI * 2); ctx.fill();
      ctx.beginPath(); ctx.ellipse(210, 98, 12, 6, 0, 0, Math.PI * 2); ctx.fill();
      ctx.restore();

      // Estrelinhas sutis
      if (animStep % 2 === 0) {
        ctx.font = "700 18px sans-serif";
        ctx.fillText("✦", 24, 40);
        ctx.fillText("✦", 218, 42);
      }
    } else if (expr === "raiva") {
      // Olhos estreitados + sobrancelhas furiosas inclinadas
      ctx.lineWidth = 9;
      ctx.beginPath();
      ctx.moveTo(46, 46); ctx.lineTo(104, 68);
      ctx.moveTo(210, 46); ctx.lineTo(152, 68);
      ctx.stroke();

      ctx.beginPath();
      ctx.ellipse(78, 78, 18, blink ? 3 : 11, 0.18, 0, Math.PI * 2);
      ctx.fill();
      ctx.beginPath();
      ctx.ellipse(178, 78, 18, blink ? 3 : 11, -0.18, 0, Math.PI * 2);
      ctx.fill();

      // Símbolo de raiva pulsando no canto
      var pulse = animStep % 2 === 0 ? 1 : 0.78;
      ctx.save();
      ctx.translate(216, 36);
      ctx.scale(pulse, pulse);
      ctx.lineWidth = 4;
      ctx.beginPath();
      ctx.moveTo(-8, -8); ctx.lineTo(-2, -2); ctx.lineTo(-8, 4);
      ctx.moveTo(8, -8); ctx.lineTo(2, -2); ctx.lineTo(8, 4);
      ctx.stroke();
      ctx.restore();
    } else if (expr === "surpreso") {
      // Olhos bem arregalados O O
      ctx.lineWidth = 7;
      ctx.beginPath(); ctx.arc(78, 68, 22, 0, Math.PI * 2); ctx.stroke();
      ctx.beginPath(); ctx.arc(178, 68, 22, 0, Math.PI * 2); ctx.stroke();
      ctx.beginPath(); ctx.arc(78, 68, 8, 0, Math.PI * 2); ctx.fill();
      ctx.beginPath(); ctx.arc(178, 68, 8, 0, Math.PI * 2); ctx.fill();
      ctx.font = "700 24px sans-serif";
      ctx.fillText("!", 218, 42);
    } else if (expr === "triste") {
      // Sobrancelhas caídas e olhos tristes
      ctx.lineWidth = 7;
      ctx.beginPath();
      ctx.moveTo(50, 58); ctx.lineTo(96, 46);
      ctx.moveTo(206, 58); ctx.lineTo(160, 46);
      ctx.stroke();
      ctx.beginPath();
      ctx.ellipse(78, 78, 16, blink ? 3 : 12, 0, 0, Math.PI * 2);
      ctx.fill();
      ctx.beginPath();
      ctx.ellipse(178, 78, 16, blink ? 3 : 12, 0, 0, Math.PI * 2);
      ctx.fill();
      // Lágrima LED
      ctx.fillStyle = "#93c5fd";
      ctx.beginPath();
      ctx.arc(198, 96, 5, 0, Math.PI * 2);
      ctx.fill();
      ctx.fillStyle = accent;
    } else if (expr === "pensando") {
      // Olhos olhando para o lado + pontinhos animados
      var lookX = Math.sin(animStep * 1.05) * 6;
      ctx.beginPath();
      ctx.ellipse(78 + lookX, 66, 16, blink ? 3 : 14, 0, 0, Math.PI * 2);
      ctx.fill();
      ctx.beginPath();
      ctx.ellipse(178 + lookX, 66, 16, blink ? 3 : 10, 0, 0, Math.PI * 2);
      ctx.fill();
      // 3 pontinhos de processamento
      for (var d = 0; d < 3; d++) {
        ctx.globalAlpha = ((animStep + d) % 3 === 0) ? 1 : 0.3;
        ctx.beginPath();
        ctx.arc(104 + d * 24, 118, 6, 0, Math.PI * 2);
        ctx.fill();
      }
      ctx.globalAlpha = 1;
    } else if (expr === "curioso") {
      // Uma sobrancelha levantada + ?
      ctx.lineWidth = 6;
      ctx.beginPath();
      ctx.moveTo(56, 48); ctx.lineTo(100, 48);
      ctx.moveTo(156, 46); ctx.quadraticCurveTo(178, 32, 200, 46);
      ctx.stroke();
      ctx.beginPath();
      ctx.ellipse(78, 74, 15, blink ? 3 : 14, 0, 0, Math.PI * 2);
      ctx.fill();
      ctx.beginPath();
      ctx.ellipse(178, 72, 18, blink ? 3 : 18, 0, 0, Math.PI * 2);
      ctx.fill();
      ctx.font = "700 24px monospace";
      ctx.fillText("?", 216, 44);
    } else if (expr === "cafe") {
      // Olhos relaxados ◡ ◡
      ctx.lineWidth = 8;
      ctx.beginPath();
      ctx.arc(78, 70, 18, Math.PI * 0.12, Math.PI * 0.88);
      ctx.stroke();
      ctx.beginPath();
      ctx.arc(178, 70, 18, Math.PI * 0.12, Math.PI * 0.88);
      ctx.stroke();
    } else {
      // Neutro amigável com piscar natural
      if (blink) {
        ctx.lineWidth = 7;
        ctx.beginPath();
        ctx.moveTo(58, 72); ctx.lineTo(98, 72);
        ctx.moveTo(158, 72); ctx.lineTo(198, 72);
        ctx.stroke();
      } else {
        ctx.beginPath();
        if (ctx.roundRect) {
          ctx.roundRect(58, 52, 40, 38, 14);
          ctx.roundRect(158, 52, 40, 38, 14);
        } else {
          ctx.rect(58, 52, 40, 38);
          ctx.rect(158, 52, 40, 38);
        }
        ctx.fill();
        // Brilhinho nos olhos
        ctx.fillStyle = "#ffffff";
        ctx.globalAlpha = 0.72;
        ctx.beginPath(); ctx.arc(86, 62, 5, 0, Math.PI * 2); ctx.fill();
        ctx.beginPath(); ctx.arc(186, 62, 5, 0, Math.PI * 2); ctx.fill();
        ctx.globalAlpha = 1;
        ctx.fillStyle = accent;
      }
    }

    // ---------------- BOCA / EQUALIZADOR DE FALA ----------------
    if (expr !== "pensando" && expr !== "dormindo") {
      if (talkLevel > 0) {
        // Barras animadas de voz sincronizadas com a fala
        var barW = 10, gap = 6, count = 5;
        var totalW = count * barW + (count - 1) * gap;
        var startX = 128 - totalW / 2;
        for (var bi = 0; bi < count; bi++) {
          var wave = Math.abs(Math.sin(talkLevel * 1.4 + bi * 1.15));
          var bh = 8 + wave * (14 + talkLevel * 3.5);
          ctx.fillRect(startX + bi * (barW + gap), 118 - bh / 2, barW, bh);
        }
      } else if (expr === "feliz") {
        ctx.lineWidth = 7;
        ctx.beginPath();
        ctx.arc(128, 102, 26, Math.PI * 0.14, Math.PI * 0.86);
        ctx.stroke();
      } else if (expr === "raiva") {
        ctx.lineWidth = 7;
        ctx.beginPath();
        ctx.moveTo(96, 124);
        ctx.lineTo(112, 112);
        ctx.lineTo(128, 122);
        ctx.lineTo(144, 112);
        ctx.lineTo(160, 124);
        ctx.stroke();
      } else if (expr === "surpreso") {
        ctx.lineWidth = 7;
        ctx.beginPath();
        ctx.ellipse(128, 120, 13, 16, 0, 0, Math.PI * 2);
        ctx.stroke();
      } else if (expr === "triste") {
        ctx.lineWidth = 6;
        ctx.beginPath();
        ctx.arc(128, 136, 20, Math.PI * 1.18, Math.PI * 1.82);
        ctx.stroke();
      } else if (expr === "curioso") {
        ctx.lineWidth = 6;
        ctx.beginPath();
        ctx.moveTo(108, 120);
        ctx.quadraticCurveTo(128, 114, 148, 122);
        ctx.stroke();
      } else {
        // Sorriso gentil (neutro / café)
        ctx.lineWidth = 6;
        ctx.beginPath();
        ctx.arc(128, 108, 18, Math.PI * 0.18, Math.PI * 0.82);
        ctx.stroke();
      }
    }

    ctx.restore();
    drawScanlines();
    tex.needsUpdate = true;
  }

  render("neutro", { blink: false, talking: false, phase: 0 });
  return { texture: tex, render: render };
}

export function disposeObject3D(root) {
  if (!root || !root.traverse) return;
  var mats = new Set();
  var texs = new Set();
  var geos = new Set();
  root.traverse(function (obj) {
    if (obj.geometry && typeof obj.geometry.dispose === "function") {
      geos.add(obj.geometry);
    }
    if (obj.material) {
      var list = Array.isArray(obj.material) ? obj.material : [obj.material];
      list.forEach(function (m) {
        if (!m) return;
        mats.add(m);
        ["map", "emissiveMap", "bumpMap", "roughnessMap", "normalMap", "alphaMap"].forEach(function (k) {
          if (m[k] && typeof m[k].dispose === "function") texs.add(m[k]);
        });
      });
    }
  });
  texs.forEach(function (t) { try { t.dispose(); } catch (_) {} });
  mats.forEach(function (m) { try { m.dispose(); } catch (_) {} });
  geos.forEach(function (g) { try { g.dispose(); } catch (_) {} });
}

export function criarAvatares(T, cena, labelsEl, el) {
  var { scene, mat } = cena;

  function escolherChassi(spec, usados) {
    var explicit = spec && (spec.modelo_robo || spec.raca_cachorro);
    if (explicit) {
      return normalizarModeloRobo(explicit);
    }
    var fn = String((spec && spec.funcao) || "").toLowerCase();
    var pref = "";
    if (fn === "mediador" || fn === "pensador") pref = "solaris";
    else if (fn === "filosofo" || fn === "documentador") pref = "zen";
    else if (fn === "cetico" || fn === "qa_seguranca") pref = "rex";
    else if (fn === "otimista" || fn === "testador") pref = "volt";
    else if (fn === "pessoa" || fn === "desenvolvedor") pref = "atlas";
    else if (fn === "estrategista" || fn === "arquiteto") pref = "echo";
    else if (fn === "criativo" || fn === "designer_ui") pref = "nova";
    else if (fn === "pragmatico" || fn === "devops") pref = "brio";
    else if (fn === "analitico" || fn === "analista_dados") pref = "cypher";
    else if (fn === "empatico" || fn === "produto") pref = "luna";
    else if (fn === "advogado_diabo" || fn === "revisor_codigo") pref = "rex";
    else if (fn === "contador_historias") pref = "solaris";

    if (!pref || (usados && (usados[pref] || 0) > 0)) {
      var best = pref || ROBOT_ORDER[0], bestC = (pref && usados) ? (usados[pref] || 0) : Infinity;
      ROBOT_ORDER.forEach(function (b) {
        var c = (usados && usados[b]) || 0;
        if (c < bestC) { bestC = c; best = b; }
      });
      pref = best;
    }
    if (usados) usados[pref] = (usados[pref] || 0) + 1;
    return pref;
  }

  function buildRobotRig(opts) {
    var modelId = normalizarModeloRobo(opts.breed || opts.modelId);
    var st = ROBOT_STYLES[modelId] || ROBOT_STYLES.atlas;

    var bodyMat = new T.MeshStandardMaterial({ color: st.body, roughness: 0.34, metalness: 0.42 });
    var trimMat = new T.MeshStandardMaterial({ color: st.trim, roughness: 0.38, metalness: 0.5 });
    var jointMat = new T.MeshStandardMaterial({ color: st.joint, roughness: 0.55, metalness: 0.62 });
    var bezelMat = new T.MeshStandardMaterial({ color: "#111827", roughness: 0.25, metalness: 0.65 });
    var ledMat = new T.MeshStandardMaterial({
      color: st.led,
      emissive: st.led,
      emissiveIntensity: 1.05,
      roughness: 0.2
    });

    var dims = {
      atlas:   { legLen: 0.42, torsoW: 0.44, torsoH: 0.50, torsoD: 0.32, headW: 0.48, headH: 0.34, headD: 0.34 },
      volt:    { legLen: 0.38, torsoW: 0.42, torsoH: 0.46, torsoD: 0.30, headW: 0.50, headH: 0.34, headD: 0.32 },
      nova:    { legLen: 0.46, torsoW: 0.38, torsoH: 0.50, torsoD: 0.28, headW: 0.46, headH: 0.33, headD: 0.34 },
      rex:     { legLen: 0.40, torsoW: 0.52, torsoH: 0.52, torsoD: 0.36, headW: 0.50, headH: 0.35, headD: 0.36 },
      luna:    { legLen: 0.40, torsoW: 0.40, torsoH: 0.46, torsoD: 0.32, headW: 0.48, headH: 0.36, headD: 0.36 },
      cypher:  { legLen: 0.44, torsoW: 0.44, torsoH: 0.50, torsoD: 0.32, headW: 0.48, headH: 0.33, headD: 0.33 },
      solaris: { legLen: 0.44, torsoW: 0.46, torsoH: 0.52, torsoD: 0.34, headW: 0.49, headH: 0.35, headD: 0.35 },
      echo:    { legLen: 0.42, torsoW: 0.43, torsoH: 0.49, torsoD: 0.32, headW: 0.52, headH: 0.38, headD: 0.34 },
      brio:    { legLen: 0.34, torsoW: 0.44, torsoH: 0.42, torsoD: 0.34, headW: 0.46, headH: 0.34, headD: 0.34 },
      zen:     { legLen: 0.40, torsoW: 0.42, torsoH: 0.48, torsoD: 0.32, headW: 0.46, headH: 0.36, headD: 0.36 }
    }[modelId];

    var rootGroup = new T.Group();
    var bodyGroup = new T.Group();
    rootGroup.add(bodyGroup);

    var hipY = dims.legLen + 0.18;
    var torsoY = hipY + dims.torsoH * 0.54;
    var shoulderY = hipY + dims.torsoH - 0.05;
    var neckY = hipY + dims.torsoH + 0.06;
    var headY = neckY + dims.headH * 0.56;

    // 1. PERNAS ARTICULADAS METÁLICAS
    var legs = [], knees = [];
    var legSpread = dims.torsoW * 0.30;
    [-legSpread, legSpread].forEach(function (dx) {
      var hip = new T.Group();
      hip.position.set(dx, hipY, 0);
      bodyGroup.add(hip);

      var hipJoint = new T.Mesh(new T.SphereGeometry(0.068, 12, 10), jointMat);
      hip.add(hipJoint);

      var upperH = dims.legLen * 0.52;
      var thigh = new T.Mesh(new T.CylinderGeometry(0.068, 0.06, upperH, 12), bodyMat);
      thigh.position.y = -upperH * 0.5;
      thigh.castShadow = true;
      hip.add(thigh);

      var knee = new T.Group();
      knee.position.set(0, -upperH, 0);
      hip.add(knee);

      var kneeJoint = new T.Mesh(new T.SphereGeometry(0.058, 10, 10), trimMat);
      knee.add(kneeJoint);

      var lowerH = dims.legLen * 0.48;
      var shin = new T.Mesh(new T.CylinderGeometry(0.058, 0.068, lowerH, 12), bodyMat);
      shin.position.y = -lowerH * 0.5;
      shin.castShadow = true;
      knee.add(shin);

      var foot = new T.Mesh(new T.BoxGeometry(0.145, 0.075, 0.21), jointMat);
      foot.position.set(0, -lowerH - 0.02, 0.035);
      foot.castShadow = true;
      knee.add(foot);

      var footTrim = new T.Mesh(new T.BoxGeometry(0.15, 0.022, 0.06), trimMat);
      footTrim.position.set(0, -lowerH - 0.01, 0.115);
      knee.add(footTrim);

      legs.push(hip);
      knees.push(knee);
    });

    // 2. CORPO / CHASSI + NÚCLEO DE ENERGIA NO PEITO
    var pelvis = new T.Mesh(new T.BoxGeometry(dims.torsoW * 0.84, 0.13, dims.torsoD * 0.84), jointMat);
    pelvis.position.set(0, hipY + 0.04, 0);
    pelvis.castShadow = true;
    bodyGroup.add(pelvis);

    var torso = new T.Mesh(new T.BoxGeometry(dims.torsoW, dims.torsoH, dims.torsoD), bodyMat);
    torso.position.set(0, torsoY, 0);
    torso.castShadow = true;
    torso.receiveShadow = true;
    bodyGroup.add(torso);

    // Painel peitoral + LED indicador de energia/estado
    var chestPlate = new T.Mesh(new T.BoxGeometry(dims.torsoW * 0.72, dims.torsoH * 0.54, 0.04), bezelMat);
    chestPlate.position.set(0, torsoY + 0.03, dims.torsoD * 0.5 + 0.008);
    bodyGroup.add(chestPlate);

    var chestCore = new T.Mesh(new T.CylinderGeometry(0.062, 0.062, 0.025, 16), ledMat);
    chestCore.rotation.x = Math.PI / 2;
    chestCore.position.set(0, torsoY + 0.04, dims.torsoD * 0.5 + 0.025);
    bodyGroup.add(chestCore);

    // Mochila de bateria traseira
    var backpack = new T.Mesh(new T.BoxGeometry(dims.torsoW * 0.64, dims.torsoH * 0.62, 0.11), trimMat);
    backpack.position.set(0, torsoY + 0.02, -dims.torsoD * 0.5 - 0.055);
    backpack.castShadow = true;
    bodyGroup.add(backpack);

    // Pescoço mecânico
    var neck = new T.Mesh(new T.CylinderGeometry(0.075, 0.09, 0.12, 12), jointMat);
    neck.position.set(0, neckY, 0);
    bodyGroup.add(neck);

    // 3. BRAÇOS ARTICULADOS + XÍCARA DE CAFÉ OPCIONAL
    var arms = [], elbows = [], coffeeMug = null;
    [-1, 1].forEach(function (side) {
      var sh = new T.Group();
      sh.position.set(side * (dims.torsoW * 0.5 + 0.065), shoulderY, 0);
      bodyGroup.add(sh);

      var pauldron = new T.Mesh(new T.SphereGeometry(0.088, 12, 10), trimMat);
      pauldron.castShadow = true;
      sh.add(pauldron);

      var upperArm = new T.Mesh(new T.CylinderGeometry(0.052, 0.046, 0.24, 10), bodyMat);
      upperArm.position.y = -0.14;
      upperArm.castShadow = true;
      sh.add(upperArm);

      var elb = new T.Group();
      elb.position.set(0, -0.26, 0);
      sh.add(elb);

      var elbowJoint = new T.Mesh(new T.SphereGeometry(0.048, 10, 8), jointMat);
      elb.add(elbowJoint);

      var forearm = new T.Mesh(new T.CylinderGeometry(0.046, 0.052, 0.21, 10), bodyMat);
      forearm.position.y = -0.11;
      forearm.castShadow = true;
      elb.add(forearm);

      var hand = new T.Mesh(new T.SphereGeometry(0.062, 10, 8), jointMat);
      hand.position.set(0, -0.23, 0.015);
      hand.castShadow = true;
      elb.add(hand);

      // Xícara de café na mão direita (para pausas no balcão de café)
      if (side === 1 && opts.isAgent) {
        var mug = new T.Group();
        mug.position.set(0, -0.25, 0.095);
        mug.visible = false;
        var cupMat = new T.MeshStandardMaterial({ color: "#f5efe6", roughness: 0.35 });
        var cupBody = new T.Mesh(new T.CylinderGeometry(0.052, 0.044, 0.11, 14), cupMat);
        cupBody.castShadow = true;
        mug.add(cupBody);
        var coffeeTop = new T.Mesh(new T.CircleGeometry(0.045, 12), new T.MeshStandardMaterial({ color: "#3b2314", roughness: 0.4 }));
        coffeeTop.rotation.x = -Math.PI / 2;
        coffeeTop.position.y = 0.046;
        mug.add(coffeeTop);
        var handle = new T.Mesh(new T.TorusGeometry(0.032, 0.009, 6, 12), cupMat);
        handle.position.set(0.052, 0, 0);
        mug.add(handle);
        var steam = [];
        for (var sp = 0; sp < 3; sp++) {
          var puff = new T.Mesh(
            new T.SphereGeometry(1, 8, 6),
            new T.MeshBasicMaterial({ color: "#fff7ed", transparent: true, opacity: 0.22, depthWrite: false })
          );
          mug.add(puff);
          steam.push(puff);
        }
        mug.userData.steam = steam;
        mug.userData.parentRotation = new T.Quaternion();
        elb.add(mug);
        coffeeMug = mug;
      }

      arms.push(sh);
      elbows.push(elb);
    });

    // 4. CABEÇA COM TELA FACIAL LED DE REAÇÕES
    var head = new T.Group();
    head.position.set(0, headY, 0);
    bodyGroup.add(head);

    var headShell = new T.Mesh(new T.BoxGeometry(dims.headW, dims.headH, dims.headD), bodyMat);
    headShell.castShadow = true;
    headShell.receiveShadow = true;
    head.add(headShell);

    // Moldura preta arredondada do visor frontal
    var visorFrame = new T.Mesh(
      new T.BoxGeometry(dims.headW * 0.88, dims.headH * 0.78, 0.04),
      bezelMat
    );
    visorFrame.position.set(0, 0, dims.headD * 0.5 + 0.004);
    head.add(visorFrame);

    // Tela facial dinâmica (CanvasTexture emissiva)
    var faceCtrl = createFaceScreenController(T, st.led, st.visor);
    var faceMat = new T.MeshStandardMaterial({
      map: faceCtrl.texture,
      emissive: new T.Color("#ffffff"),
      emissiveMap: faceCtrl.texture,
      emissiveIntensity: 1.15,
      roughness: 0.16,
      metalness: 0.05
    });
    var facePlane = new T.Mesh(
      new T.PlaneGeometry(dims.headW * 0.80, dims.headH * 0.68),
      faceMat
    );
    facePlane.position.set(0, 0, dims.headD * 0.5 + 0.027);
    head.add(facePlane);

    // Módulos laterais (fones/sensores)
    [-1, 1].forEach(function (side) {
      var earCap = new T.Mesh(new T.CylinderGeometry(0.072, 0.072, 0.05, 14), trimMat);
      earCap.rotation.z = Math.PI / 2;
      earCap.position.set(side * (dims.headW * 0.5 + 0.022), 0, 0);
      head.add(earCap);
    });

    // Antenas / detalhes de topo por modelo (animados via `ears`)
    var ears = [];
    function addAntenna(x, y, z, h, rotZ) {
      var piv = new T.Group();
      piv.position.set(x, y, z);
      piv.rotation.z = rotZ || 0;
      var stem = new T.Mesh(new T.CylinderGeometry(0.014, 0.018, h, 8), jointMat);
      stem.position.y = h * 0.5;
      piv.add(stem);
      var tip = new T.Mesh(new T.SphereGeometry(0.036, 10, 8), ledMat);
      tip.position.y = h;
      piv.add(tip);
      head.add(piv);
      ears.push(piv);
    }

    var topY = dims.headH * 0.5;
    if (st.antenna === "twin" || st.antenna === "ears") {
      addAntenna(-0.13, topY, 0, st.antenna === "ears" ? 0.22 : 0.18, 0.16);
      addAntenna(0.13, topY, 0, st.antenna === "ears" ? 0.22 : 0.18, -0.16);
    } else if (st.antenna === "horns") {
      addAntenna(-0.16, topY - 0.01, 0.02, 0.15, 0.35);
      addAntenna(0.16, topY - 0.01, 0.02, 0.15, -0.35);
    } else if (st.antenna === "crown") {
      addAntenna(-0.12, topY, 0, 0.13, 0.18);
      addAntenna(0, topY, 0, 0.19, 0);
      addAntenna(0.12, topY, 0, 0.13, -0.18);
    } else if (st.antenna === "halo") {
      var halo = new T.Mesh(new T.TorusGeometry(0.18, 0.018, 8, 24), ledMat);
      halo.rotation.x = Math.PI / 2;
      halo.position.set(0, topY + 0.11, 0);
      head.add(halo);
      ears.push(halo);
    } else if (st.antenna === "radar") {
      var rPiv = new T.Group();
      rPiv.position.set(0, topY, 0);
      var rStem = new T.Mesh(new T.CylinderGeometry(0.016, 0.02, 0.12, 8), jointMat);
      rStem.position.y = 0.06;
      rPiv.add(rStem);
      var dish = new T.Mesh(new T.CylinderGeometry(0.11, 0.03, 0.05, 14), trimMat);
      dish.position.y = 0.14;
      dish.rotation.x = 0.35;
      rPiv.add(dish);
      head.add(rPiv);
      ears.push(rPiv);
    } else if (st.antenna === "fin") {
      var fin = new T.Mesh(new T.BoxGeometry(0.035, 0.14, 0.24), trimMat);
      fin.position.set(0, topY + 0.06, -0.02);
      head.add(fin);
      ears.push(fin);
    } else {
      addAntenna(0, topY, 0, 0.19, 0);
    }

    // Coroa discreta extra para o Mediador
    if (opts.funcao === "mediador") {
      var badge = new T.Mesh(new T.OctahedronGeometry(0.05, 0), new T.MeshStandardMaterial({
        color: "#fbbf24", emissive: "#f59e0b", emissiveIntensity: 0.9, metalness: 0.7, roughness: 0.2
      }));
      badge.position.set(0, topY + 0.24, 0);
      head.add(badge);
    }

    return {
      g: rootGroup,
      bodyGroup: bodyGroup,
      head: head,
      arms: arms,
      elbows: elbows,
      legs: legs,
      knees: knees,
      ears: ears,
      tail: null,
      eyeGroups: [],
      mouth: null,
      coffeeMug: coffeeMug,
      faceCtrl: faceCtrl,
      chestCoreMat: ledMat,
      breed: modelId,
      modelId: modelId
    };
  }

  function buildAgentMesh(spec, home, ch) {
    var modelId = ch ? normalizarModeloRobo(ch) : escolherChassi(spec, null);
    var rig = buildRobotRig({ breed: modelId, isAgent: true, funcao: spec.funcao });
    if (home) {
      rig.g.position.set(home.x || 0, home.y || 0, home.z || 0);
      rig.g.rotation.y = home.yaw || 0;
    }

    var ringMat = mat("#34d399", 0.35, 0.2, "#10b981", 1.25);
    var ring = new T.Mesh(new T.TorusGeometry(0.56, 0.032, 8, 28), ringMat);
    ring.rotation.x = Math.PI / 2;
    ring.position.y = 0.05;
    ring.visible = false;
    rig.g.add(ring);

    scene.add(rig.g);

    var label = el("div", { class: "agentlabel", text: spec.name });
    var emoteEl = el("div", { class: "agentemote", hidden: true });
    var zzzEl = el("div", { class: "agentzzz", hidden: true, text: "Zzz" });

    var bubbleTitle = el("strong", { text: spec.name });
    var bubbleReplay = el("button", { type: "button", class: "aa-bbl-btn", title: "Reler fala", text: "↺" });
    var bubbleFast = el("button", { type: "button", class: "aa-bbl-btn", title: "Mostrar tudo", text: "⏭" });
    var bubbleClose = el("button", { type: "button", class: "aa-bbl-btn", title: "Fechar balão", text: "✕" });
    var bubbleBodyText = document.createTextNode("");
    var bubbleCursor = el("span", { class: "aa-cursor", text: "▍" });
    var bubbleBody = el("div", { class: "aa-bubble-body" }, [bubbleBodyText, bubbleCursor]);
    var bubble = el("div", { class: "aa-bubble", hidden: true }, [
      el("div", { class: "aa-bubble-head" }, [bubbleTitle, el("div", { class: "row" }, [bubbleReplay, bubbleFast, bubbleClose])]),
      bubbleBody
    ]);
    labelsEl.append(label, emoteEl, zzzEl, bubble);

    return {
      chassis: rig.modelId,
      hoverGroup: null,
      extraLegs: [],
      wheels: [],
      orbitRings: [],
      coffeeMug: rig.coffeeMug,
      faceCtrl: rig.faceCtrl,
      chestCoreMat: rig.chestCoreMat,
      faceReaction: "neutro",
      faceReactionUntil: 0,
      g: rig.g,
      bodyGroup: rig.bodyGroup,
      head: rig.head,
      arms: rig.arms,
      elbows: rig.elbows,
      legs: rig.legs,
      knees: rig.knees,
      ears: rig.ears,
      tail: null,
      eyeGroups: [],
      mouth: null,
      ring: ring,
      ringMat: ringMat,
      label: label,
      emoteEl: emoteEl,
      zzzEl: zzzEl,
      bubble: bubble,
      bubbleTitle: bubbleTitle,
      bubbleBody: bubbleBody,
      bubbleBodyText: bubbleBodyText,
      bubbleCursor: bubbleCursor,
      bubbleReplay: bubbleReplay,
      bubbleFast: bubbleFast,
      bubbleClose: bubbleClose
    };
  }

  /* ---------------- Modelo 3D do Operador (Robô escolhível pelo usuário + Multiplayer Nostr) ---------------- */
  function criarOperador(opts) {
    opts = opts || {};
    var curModel = normalizarModeloRobo(opts.breed || opts.modelId);
    var curReaction = opts.reaction || "neutro";
    var g = new T.Group();
    g.position.set(opts.x || 0, opts.y || 0.15, opts.z || 6.4);
    scene.add(g);

    var rig = null;
    function rebuildVisual(nextModel) {
      if (rig && rig.g) {
        g.remove(rig.g);
        disposeObject3D(rig.g);
      }
      curModel = normalizarModeloRobo(nextModel);
      rig = buildRobotRig({ breed: curModel, isAgent: false, funcao: "" });
      g.add(rig.g);
      var opRing = new T.Mesh(
        new T.TorusGeometry(0.46, 0.025, 8, 24),
        new T.MeshStandardMaterial({ color: opts.accent || "#34d399", emissive: opts.accent || "#10b981", emissiveIntensity: 0.9, roughness: 0.35 })
      );
      opRing.rotation.x = Math.PI / 2;
      opRing.position.y = 0.04;
      rig.g.add(opRing);
      if (rig.faceCtrl) rig.faceCtrl.render(curReaction, { blink: false, talking: false, phase: 0 });
    }
    rebuildVisual(curModel);

    var label = null;
    if (opts.showLabel) {
      label = el("div", { class: "agentlabel operator-label", text: opts.name || "Operador" });
      label.append(el("small", { text: (opts.role || "Operador") + " · " + curModel }));
      labelsEl.append(label);
    }

    return {
      id: opts.id || "local",
      name: opts.name || "Você",
      get breed() { return curModel; },
      get reaction() { return curReaction; },
      setBreed: function (b) {
        var norm = normalizarModeloRobo(b);
        if (norm && norm !== curModel) {
          rebuildVisual(norm);
          if (label) {
            label.textContent = opts.name || "Operador";
            label.append(el("small", { text: (opts.role || "Operador") + " · " + curModel }));
          }
        }
      },
      setReaction: function (r) {
        curReaction = r || "neutro";
        if (rig && rig.faceCtrl) rig.faceCtrl.render(curReaction, { blink: false, talking: false, phase: 0 });
      },
      g: g,
      get bodyGroup() { return rig.bodyGroup; },
      get head() { return rig.head; },
      get arms() { return rig.arms; },
      get legs() { return rig.legs; },
      label: label,
      setFirstPersonMode: function (isFp) { g.visible = !isFp; },
      updatePose: function (dt, elapsed, pos, yaw, speed, sitting) {
        g.position.set(pos.x, pos.y, pos.z);
        g.rotation.y = yaw + Math.PI;
        var moving = speed > 0.15;
        var blinkCycle = elapsed % 4.3;
        var isBlink = blinkCycle > 4.14;
        if (rig && rig.faceCtrl) {
          rig.faceCtrl.render(curReaction, { blink: isBlink, talking: false, phase: elapsed });
        }
        rig.ears.forEach(function (ear, index) {
          ear.rotation.x = Math.sin(elapsed * (moving ? 10 : 2.3) + index * 0.55) * (moving ? 0.12 : 0.03);
        });
        var pitch = moving && !sitting ? Math.sin(elapsed * 10) * 0.065 : Math.sin(elapsed * 1.7) * 0.022;
        rig.head.rotation.x += (pitch - rig.head.rotation.x) * Math.min(1, dt * 8);
        if (sitting) {
          rig.bodyGroup.position.y = -0.14;
          rig.legs[0].rotation.x = -1.35; rig.legs[1].rotation.x = -1.35;
          rig.knees[0].rotation.x = 1.35; rig.knees[1].rotation.x = 1.35;
          rig.arms[0].rotation.x = -0.32; rig.arms[1].rotation.x = -0.32;
          rig.elbows[0].rotation.x = -0.4; rig.elbows[1].rotation.x = -0.4;
        } else if (moving) {
          var sw = Math.sin(elapsed * 10) * 0.55;
          rig.bodyGroup.position.y = Math.abs(Math.sin(elapsed * 10)) * 0.05;
          rig.legs[0].rotation.x = sw; rig.legs[1].rotation.x = -sw;
          rig.knees[0].rotation.x = Math.max(0, -sw * 0.7); rig.knees[1].rotation.x = Math.max(0, sw * 0.7);
          rig.arms[0].rotation.x = -sw * 0.58; rig.arms[1].rotation.x = sw * 0.58;
          rig.elbows[0].rotation.x = -0.2; rig.elbows[1].rotation.x = -0.2;
        } else {
          rig.bodyGroup.position.y = Math.sin(elapsed * 2.2) * 0.015;
          rig.legs[0].rotation.x *= 0.85; rig.legs[1].rotation.x *= 0.85;
          rig.knees[0].rotation.x *= 0.85; rig.knees[1].rotation.x *= 0.85;
          rig.arms[0].rotation.x *= 0.85; rig.arms[1].rotation.x *= 0.85;
          rig.elbows[0].rotation.x = -0.15; rig.elbows[1].rotation.x = -0.15;
        }
      },
      destroy: function () {
        scene.remove(g);
        disposeObject3D(g);
        if (label) label.remove();
      }
    };
  }

  function criarGerenciadorOperadores() {
    var local = null;
    var remotes = new Map();
    return {
      createLocal: function (opts) {
        if (local) local.destroy();
        local = criarOperador(Object.assign({ id: "local", name: "Você", role: "Operador", showLabel: false }, opts || {}));
        return local;
      },
      getLocal: function () { return local; },
      upsertRemote: function (id, state) {
        state = state || {};
        var op = remotes.get(id);
        if (!op) {
          op = criarOperador({
            id: id,
            name: state.name || ("Operador " + id),
            role: state.role || "Operador (Nostr)",
            breed: state.breed || "atlas",
            reaction: state.reaction || "neutro",
            accent: state.accent || "#38bdf8",
            showLabel: true
          });
          remotes.set(id, op);
        } else {
          if (state.breed) op.setBreed(state.breed);
          if (state.reaction) op.setReaction(state.reaction);
        }
        if (state.pos) {
          op.updatePose(0.016, performance.now() / 1000, state.pos, state.yaw || 0, state.speed || 0, Boolean(state.sitting));
        }
        return op;
      },
      removeRemote: function (id) {
        var op = remotes.get(id);
        if (op) { op.destroy(); remotes.delete(id); }
      },
      listRemotes: function () { return Array.from(remotes.values()); },
      destroyAll: function () {
        if (local) { local.destroy(); local = null; }
        remotes.forEach(function (op) { op.destroy(); });
        remotes.clear();
      }
    };
  }

  return { escolherChassi, buildAgentMesh, criarOperador, criarGerenciadorOperadores };
}
