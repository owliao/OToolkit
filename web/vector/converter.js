/**
 * Pure zero-dependency Android VectorDrawable XML <-> SVG converter and safe SVG DOM builder.
 * Runs in browser WebViews (using DOMParser + createElementNS) and in Node.js unit tests.
 */
(function (root) {
  "use strict";

  const SVG_NS = "http://www.w3.org/2000/svg";

  const CSS_NAMED_COLORS = {
    black: "#000000",
    white: "#FFFFFF",
    red: "#FF0000",
    green: "#008000",
    lime: "#00FF00",
    blue: "#0000FF",
    yellow: "#FFFF00",
    cyan: "#00FFFF",
    aqua: "#00FFFF",
    magenta: "#FF00FF",
    fuchsia: "#FF00FF",
    silver: "#C0C0C0",
    gray: "#808080",
    grey: "#808080",
    maroon: "#800000",
    olive: "#808000",
    purple: "#800080",
    teal: "#008080",
    navy: "#000080",
    orange: "#FFA500",
    pink: "#FFC0CB",
    brown: "#A52A2A",
    coral: "#FF7F50",
    gold: "#FFD700",
    indigo: "#4B0082",
    violet: "#EE82EE",
    darkgray: "#A9A9A9",
    darkgrey: "#A9A9A9",
    lightgray: "#D3D3D3",
    lightgrey: "#D3D3D3",
  };

  function clamp(v, lo, hi) {
    return Math.max(lo, Math.min(hi, v));
  }

  function fmtNum(v) {
    if (!Number.isFinite(v)) return "0";
    const rounded = Math.round(v * 10000) / 10000;
    const fixed = Math.abs(rounded) < 1e-9 ? 0 : rounded;
    if (Math.abs(fixed - Math.round(fixed)) < 1e-6) {
      return String(Math.round(fixed));
    }
    return fixed.toFixed(4).replace(/0+$/, "").replace(/\.$/, "");
  }

  function escapeXmlAttr(str) {
    return String(str)
      .replace(/&/g, "&amp;")
      .replace(/</g, "&lt;")
      .replace(/>/g, "&gt;")
      .replace(/"/g, "&quot;")
      .replace(/'/g, "&apos;");
  }

  function parseDimension(raw) {
    if (raw == null) return null;
    const s = String(raw).trim();
    if (!s) return null;
    const stripped = s.replace(/(dip|dp|px|sp|pt|mm|cm|in)$/i, "").trim();
    const num = Number(stripped);
    return Number.isFinite(num) ? num : null;
  }

  function parseNumber(raw, fallback) {
    if (raw == null) return fallback;
    const num = Number(String(raw).trim());
    return Number.isFinite(num) ? num : fallback;
  }

  function parseAlphaValue(raw) {
    if (raw == null) return null;
    const s = String(raw).trim();
    if (!s) return null;
    if (s.endsWith("%")) {
      const pct = Number(s.slice(0, -1).trim());
      return Number.isFinite(pct) ? clamp(pct / 100, 0, 1) : null;
    }
    const v = Number(s);
    return Number.isFinite(v) ? clamp(v, 0, 1) : null;
  }

  function parseNumberList(raw) {
    if (!raw) return [];
    const tokens = String(raw)
      .trim()
      .split(/[\s,]+/)
      .filter(Boolean);
    const out = [];
    for (const t of tokens) {
      const n = Number(t);
      if (Number.isFinite(n)) out.push(n);
    }
    return out;
  }

  function sanitizeAndroidDrawableName(stem) {
    const raw = String(stem || "").trim();
    let out = "";
    let prevUnderscore = false;
    for (let i = 0; i < raw.length; i++) {
      const ch = raw[i];
      if (/[a-zA-Z0-9]/.test(ch)) {
        out += ch.toLowerCase();
        prevUnderscore = false;
      } else if (!prevUnderscore && out.length > 0) {
        out += "_";
        prevUnderscore = true;
      }
    }
    out = out.replace(/_+$/, "");
    if (!out) return "ic_vector";
    return /^[0-9]/.test(out) ? "ic_" + out : out;
  }

  function parseAndroidColor(raw, fallbackColor) {
    const fb = fallbackColor || "#8899AA";
    const s = String(raw || "").trim();
    if (!s || s.toLowerCase() === "none" || s === "@null") {
      return { hexRgb: "", alpha: 0, isNone: true, unresolvedRef: null };
    }
    const lower = s.toLowerCase();
    if (lower === "@android:color/transparent") {
      return { hexRgb: "#000000", alpha: 0, isNone: true, unresolvedRef: null };
    }
    if (lower === "@android:color/white") {
      return { hexRgb: "#FFFFFF", alpha: 1, isNone: false, unresolvedRef: null };
    }
    if (lower === "@android:color/black") {
      return { hexRgb: "#000000", alpha: 1, isNone: false, unresolvedRef: null };
    }
    if (s.startsWith("@") || s.startsWith("?")) {
      return { hexRgb: fb, alpha: 1, isNone: false, unresolvedRef: s };
    }
    if (s.startsWith("#")) {
      const hex = s.slice(1);
      if (/^[0-9a-fA-F]+$/.test(hex)) {
        if (hex.length === 3) {
          return {
            hexRgb: ("#" + hex[0] + hex[0] + hex[1] + hex[1] + hex[2] + hex[2]).toUpperCase(),
            alpha: 1,
            isNone: false,
            unresolvedRef: null,
          };
        }
        if (hex.length === 4) {
          const a = parseInt(hex[0] + hex[0], 16) / 255;
          return {
            hexRgb: ("#" + hex[1] + hex[1] + hex[2] + hex[2] + hex[3] + hex[3]).toUpperCase(),
            alpha: a,
            isNone: false,
            unresolvedRef: null,
          };
        }
        if (hex.length === 6) {
          return { hexRgb: ("#" + hex).toUpperCase(), alpha: 1, isNone: false, unresolvedRef: null };
        }
        if (hex.length === 8) {
          const a = parseInt(hex.slice(0, 2), 16) / 255;
          return {
            hexRgb: ("#" + hex.slice(2, 8)).toUpperCase(),
            alpha: a,
            isNone: false,
            unresolvedRef: null,
          };
        }
      }
    }
    if (CSS_NAMED_COLORS[lower]) {
      return { hexRgb: CSS_NAMED_COLORS[lower], alpha: 1, isNone: false, unresolvedRef: null };
    }
    return { hexRgb: fb, alpha: 1, isNone: false, unresolvedRef: s };
  }

  function parseSvgColor(raw) {
    const s = String(raw || "").trim();
    const lower = s.toLowerCase();
    if (!s || lower === "none" || lower === "transparent") {
      return { hexRgb: "", alpha: 0, isNone: true, unresolvedRef: null };
    }
    if (lower === "currentcolor") {
      return { hexRgb: "#000000", alpha: 1, isNone: false, unresolvedRef: null };
    }
    if (s.startsWith("#")) {
      const hex = s.slice(1);
      if (/^[0-9a-fA-F]+$/.test(hex)) {
        if (hex.length === 3) {
          return {
            hexRgb: ("#" + hex[0] + hex[0] + hex[1] + hex[1] + hex[2] + hex[2]).toUpperCase(),
            alpha: 1,
            isNone: false,
            unresolvedRef: null,
          };
        }
        if (hex.length === 4) {
          const a = parseInt(hex[3] + hex[3], 16) / 255;
          return {
            hexRgb: ("#" + hex[0] + hex[0] + hex[1] + hex[1] + hex[2] + hex[2]).toUpperCase(),
            alpha: a,
            isNone: false,
            unresolvedRef: null,
          };
        }
        if (hex.length === 6) {
          return { hexRgb: ("#" + hex).toUpperCase(), alpha: 1, isNone: false, unresolvedRef: null };
        }
        if (hex.length === 8) {
          const a = parseInt(hex.slice(6, 8), 16) / 255;
          return {
            hexRgb: ("#" + hex.slice(0, 6)).toUpperCase(),
            alpha: a,
            isNone: false,
            unresolvedRef: null,
          };
        }
      }
    }
    const rgbMatch = /^rgba?\(([^)]+)\)$/i.exec(s);
    if (rgbMatch) {
      const parts = rgbMatch[1]
        .split(/[\s,/]+/)
        .map((p) => p.trim())
        .filter(Boolean);
      if (parts.length >= 3) {
        const ch = (tok) => {
          if (tok.endsWith("%")) {
            return Math.round((clamp(Number(tok.slice(0, -1)), 0, 100) / 100) * 255);
          }
          return Math.round(clamp(Number(tok) || 0, 0, 255));
        };
        const r = ch(parts[0]).toString(16).padStart(2, "0");
        const g = ch(parts[1]).toString(16).padStart(2, "0");
        const b = ch(parts[2]).toString(16).padStart(2, "0");
        const a = parts[3] != null ? (parseAlphaValue(parts[3]) ?? 1) : 1;
        return {
          hexRgb: ("#" + r + g + b).toUpperCase(),
          alpha: a,
          isNone: false,
          unresolvedRef: null,
        };
      }
    }
    if (CSS_NAMED_COLORS[lower]) {
      return { hexRgb: CSS_NAMED_COLORS[lower], alpha: 1, isNone: false, unresolvedRef: null };
    }
    return { hexRgb: "#000000", alpha: 1, isNone: false, unresolvedRef: s };
  }

  function toAndroidArgb(hexRgb, alpha) {
    const clean = String(hexRgb || "#000000").replace(/^#/, "").toUpperCase();
    const clamped = clamp(alpha == null ? 1 : alpha, 0, 1);
    if (clean.length !== 6) return "#" + clean;
    if (Math.abs(clamped - 1) < 0.002) return "#" + clean;
    const a = Math.round(clamped * 255)
      .toString(16)
      .padStart(2, "0")
      .toUpperCase();
    return "#" + a + clean;
  }

  // Lightweight XML parser fallback when DOMParser is absent (Node.js unit test runner).
  function decodeXmlEntities(str) {
    return String(str)
      .replace(/&quot;/g, '"')
      .replace(/&apos;/g, "'")
      .replace(/&lt;/g, "<")
      .replace(/&gt;/g, ">")
      .replace(/&amp;/g, "&");
  }

  function parseXmlSimple(xmlText) {
    const cleaned = String(xmlText)
      .replace(/^\uFEFF/, "")
      .replace(/<\?[\s\S]*?\?>/g, "")
      .replace(/<!--[\s\S]*?-->/g, "")
      .replace(/<!DOCTYPE[^>]*>/gi, "");

    const stack = [];
    let rootNode = null;
    const tagRe = /<(\/?)([A-Za-z_][\w:.-]*)((?:\s+[^<>]*?)?)(\/?)>/g;
    let m;
    while ((m = tagRe.exec(cleaned)) !== null) {
      const isClose = m[1] === "/";
      const fullName = m[2];
      const attrChunk = m[3] || "";
      const isSelfClosing = m[4] === "/";
      const localName = fullName.includes(":") ? fullName.split(":").pop() : fullName;

      if (isClose) {
        if (!stack.length) {
          return { error: "Unexpected closing tag </" + fullName + ">" };
        }
        const top = stack.pop();
        if (top.localName !== localName) {
          return { error: "Mismatched closing tag </" + fullName + "> (expected </" + top.tagName + ">)" };
        }
        continue;
      }

      const attrs = {};
      const attrRe = /([A-Za-z_][\w:.-]*)\s*=\s*(?:"([^"]*)"|'([^']*)')/g;
      let am;
      while ((am = attrRe.exec(attrChunk)) !== null) {
        const key = am[1];
        const val = decodeXmlEntities(am[2] !== undefined ? am[2] : am[3]);
        attrs[key] = val;
        if (key.includes(":")) {
          const loc = key.split(":").pop();
          if (!(loc in attrs)) attrs[loc] = val;
        }
      }

      const el = { tagName: fullName, localName, attrs, children: [] };
      if (stack.length > 0) {
        stack[stack.length - 1].children.push(el);
      } else if (!rootNode) {
        rootNode = el;
      }
      if (!isSelfClosing) {
        stack.push(el);
      }
    }

    if (stack.length > 0) {
      return { error: "Unclosed tag <" + stack[stack.length - 1].tagName + ">" };
    }
    if (!rootNode) {
      return { error: "No root XML element found" };
    }
    return { root: rootNode };
  }

  function parseXmlToTree(xmlText) {
    if (typeof DOMParser !== "undefined") {
      const parser = new DOMParser();
      const dom = parser.parseFromString(xmlText, "application/xml");
      const errEl = dom.getElementsByTagName("parsererror")[0];
      if (errEl) {
        return { error: (errEl.textContent || "XML syntax error").trim() };
      }
      const convertEl = (el) => {
        const attrs = {};
        for (let i = 0; i < el.attributes.length; i++) {
          const a = el.attributes[i];
          attrs[a.name] = a.value;
          if (a.localName && !(a.localName in attrs)) {
            attrs[a.localName] = a.value;
          }
        }
        const children = [];
        for (let i = 0; i < el.children.length; i++) {
          children.push(convertEl(el.children[i]));
        }
        return {
          tagName: el.tagName,
          localName: el.localName || el.tagName.split(":").pop(),
          attrs,
          children,
        };
      };
      if (!dom.documentElement) {
        return { error: "Empty XML document" };
      }
      return { root: convertEl(dom.documentElement) };
    }
    return parseXmlSimple(xmlText);
  }

  function getAndroidAttr(attrs, name) {
    const prefixed = "android:" + name;
    if (prefixed in attrs) return attrs[prefixed];
    if (name in attrs) return attrs[name];
    return undefined;
  }

  // -------------------------------------------------------------------------
  // 1. Android VectorDrawable XML -> IR
  // -------------------------------------------------------------------------

  function parseVectorDrawable(xmlText) {
    const trimmed = String(xmlText || "").trim();
    if (!trimmed) {
      return { ok: false, kind: "empty", message: "Document is empty." };
    }
    const parsed = parseXmlToTree(trimmed);
    if (parsed.error) {
      return { ok: false, kind: "syntax", message: parsed.error };
    }
    const rootEl = parsed.root;
    if (rootEl.localName !== "vector") {
      return {
        ok: false,
        kind: "not-vector",
        rootTag: rootEl.localName,
        message: "This XML file has root <" + rootEl.localName + "> rather than <vector>.",
      };
    }

    const warnings = [];
    const viewportWidth = Math.max(0.001, parseDimension(getAndroidAttr(rootEl.attrs, "viewportWidth")) || 24);
    const viewportHeight = Math.max(0.001, parseDimension(getAndroidAttr(rootEl.attrs, "viewportHeight")) || 24);
    const width = Math.max(0.001, parseDimension(getAndroidAttr(rootEl.attrs, "width")) || viewportWidth);
    const height = Math.max(0.001, parseDimension(getAndroidAttr(rootEl.attrs, "height")) || viewportHeight);
    const alpha = clamp(parseNumber(getAndroidAttr(rootEl.attrs, "alpha"), 1), 0, 1);
    const tint = getAndroidAttr(rootEl.attrs, "tint") || null;
    if (tint) {
      const tc = parseAndroidColor(tint);
      if (tc.unresolvedRef) warnings.push("Unresolved android:tint reference: " + tc.unresolvedRef);
    }
    const autoMirrored = String(getAndroidAttr(rootEl.attrs, "autoMirrored") || "").toLowerCase() === "true";

    const parseGradientEl = (gradEl) => {
      const gtype = String(getAndroidAttr(gradEl.attrs, "type") || "linear").toLowerCase();
      let kind;
      if (gtype === "radial") {
        kind = {
          type: "radial",
          centerX: parseNumber(getAndroidAttr(gradEl.attrs, "centerX"), 0),
          centerY: parseNumber(getAndroidAttr(gradEl.attrs, "centerY"), 0),
          radius: parseNumber(getAndroidAttr(gradEl.attrs, "gradientRadius"), 12),
        };
      } else {
        if (gtype === "sweep") {
          warnings.push("Sweep gradients are approximated as linear gradients in SVG preview.");
        }
        kind = {
          type: "linear",
          startX: parseNumber(getAndroidAttr(gradEl.attrs, "startX"), 0),
          startY: parseNumber(getAndroidAttr(gradEl.attrs, "startY"), 0),
          endX: parseNumber(getAndroidAttr(gradEl.attrs, "endX"), viewportWidth),
          endY: parseNumber(getAndroidAttr(gradEl.attrs, "endY"), viewportHeight),
        };
      }
      const stops = [];
      for (const child of gradEl.children) {
        if (child.localName === "item") {
          const color = getAndroidAttr(child.attrs, "color");
          if (color) {
            stops.push({
              offset: clamp(parseNumber(getAndroidAttr(child.attrs, "offset"), 0), 0, 1),
              color,
            });
          }
        }
      }
      if (stops.length === 0) {
        const sc = getAndroidAttr(gradEl.attrs, "startColor");
        const cc = getAndroidAttr(gradEl.attrs, "centerColor");
        const ec = getAndroidAttr(gradEl.attrs, "endColor");
        if (sc) stops.push({ offset: 0, color: sc });
        if (cc) stops.push({ offset: 0.5, color: cc });
        if (ec) stops.push({ offset: 1, color: ec });
      }
      return { kind, stops };
    };

    const parseChildren = (children) => {
      const out = [];
      for (const el of children) {
        if (el.localName === "group") {
          out.push({
            type: "group",
            name: getAndroidAttr(el.attrs, "name") || null,
            rotation: parseNumber(getAndroidAttr(el.attrs, "rotation"), 0),
            pivotX: parseNumber(getAndroidAttr(el.attrs, "pivotX"), 0),
            pivotY: parseNumber(getAndroidAttr(el.attrs, "pivotY"), 0),
            scaleX: parseNumber(getAndroidAttr(el.attrs, "scaleX"), 1),
            scaleY: parseNumber(getAndroidAttr(el.attrs, "scaleY"), 1),
            translateX: parseNumber(getAndroidAttr(el.attrs, "translateX"), 0),
            translateY: parseNumber(getAndroidAttr(el.attrs, "translateY"), 0),
            children: parseChildren(el.children),
          });
        } else if (el.localName === "clip-path") {
          out.push({
            type: "clip-path",
            name: getAndroidAttr(el.attrs, "name") || null,
            pathData: String(getAndroidAttr(el.attrs, "pathData") || "").trim(),
          });
        } else if (el.localName === "path") {
          const fillColor = getAndroidAttr(el.attrs, "fillColor") || null;
          const strokeColor = getAndroidAttr(el.attrs, "strokeColor") || null;
          if (fillColor) {
            const fc = parseAndroidColor(fillColor);
            if (fc.unresolvedRef) warnings.push("Unresolved fillColor reference: " + fc.unresolvedRef);
          }
          if (strokeColor) {
            const sc = parseAndroidColor(strokeColor);
            if (sc.unresolvedRef) warnings.push("Unresolved strokeColor reference: " + sc.unresolvedRef);
          }
          const pathNode = {
            type: "path",
            name: getAndroidAttr(el.attrs, "name") || null,
            pathData: String(getAndroidAttr(el.attrs, "pathData") || "").trim(),
            fillColor,
            fillGradient: null,
            fillAlpha: clamp(parseNumber(getAndroidAttr(el.attrs, "fillAlpha"), 1), 0, 1),
            strokeColor,
            strokeGradient: null,
            strokeWidth: parseDimension(getAndroidAttr(el.attrs, "strokeWidth")) || 0,
            strokeAlpha: clamp(parseNumber(getAndroidAttr(el.attrs, "strokeAlpha"), 1), 0, 1),
            strokeLineCap: getAndroidAttr(el.attrs, "strokeLineCap") || null,
            strokeLineJoin: getAndroidAttr(el.attrs, "strokeLineJoin") || null,
            strokeMiterLimit: getAndroidAttr(el.attrs, "strokeMiterLimit") != null
              ? parseNumber(getAndroidAttr(el.attrs, "strokeMiterLimit"), null)
              : null,
            fillType: getAndroidAttr(el.attrs, "fillType") || null,
            trimPathStart: parseNumber(getAndroidAttr(el.attrs, "trimPathStart"), 0),
            trimPathEnd: parseNumber(getAndroidAttr(el.attrs, "trimPathEnd"), 1),
            trimPathOffset: parseNumber(getAndroidAttr(el.attrs, "trimPathOffset"), 0),
          };
          if (!pathNode.pathData) {
            warnings.push("<path> is missing android:pathData.");
          }
          for (const sub of el.children) {
            if (sub.localName === "attr") {
              const target = String(sub.attrs.name || "");
              const gradEl = sub.children.find((c) => c.localName === "gradient");
              if (gradEl) {
                const grad = parseGradientEl(gradEl);
                if (target.endsWith("strokeColor")) {
                  pathNode.strokeGradient = grad;
                } else {
                  pathNode.fillGradient = grad;
                }
              }
            }
          }
          out.push(pathNode);
        } else {
          warnings.push("Ignored unsupported tag <" + el.localName + ">.");
        }
      }
      return out;
    };

    return {
      ok: true,
      doc: {
        width,
        height,
        viewportWidth,
        viewportHeight,
        alpha,
        tint,
        autoMirrored,
        nodes: parseChildren(rootEl.children),
        warnings,
      },
    };
  }

  function countNodes(nodes) {
    let paths = 0;
    let groups = 0;
    const walk = (list) => {
      for (const n of list) {
        if (n.type === "path") paths++;
        else if (n.type === "group") {
          groups++;
          walk(n.children);
        }
      }
    };
    walk(nodes);
    return { paths, groups };
  }

  function buildGroupTransform(g) {
    const parts = [];
    if (Math.abs(g.translateX) > 1e-6 || Math.abs(g.translateY) > 1e-6) {
      parts.push("translate(" + fmtNum(g.translateX) + " " + fmtNum(g.translateY) + ")");
    }
    const hasPivot = Math.abs(g.pivotX) > 1e-6 || Math.abs(g.pivotY) > 1e-6;
    const hasRot = Math.abs(g.rotation) > 1e-6;
    const hasScale = Math.abs(g.scaleX - 1) > 1e-6 || Math.abs(g.scaleY - 1) > 1e-6;
    if (hasPivot && (hasRot || hasScale)) {
      parts.push("translate(" + fmtNum(g.pivotX) + " " + fmtNum(g.pivotY) + ")");
    }
    if (hasRot) parts.push("rotate(" + fmtNum(g.rotation) + ")");
    if (hasScale) parts.push("scale(" + fmtNum(g.scaleX) + " " + fmtNum(g.scaleY) + ")");
    if (hasPivot && (hasRot || hasScale)) {
      parts.push("translate(" + fmtNum(-g.pivotX) + " " + fmtNum(-g.pivotY) + ")");
    }
    return parts.join(" ");
  }

  // -------------------------------------------------------------------------
  // 2. IR -> Safe SVG DOM (createElementNS only, zero raw markup injection)
  // -------------------------------------------------------------------------

  function buildSvgElement(doc, opts) {
    const options = opts || {};
    const fallbackColor = options.tintOverride || options.fallbackColor || "#8899AA";
    const activeTint = options.tintOverride || (doc.tint ? parseAndroidColor(doc.tint, fallbackColor).hexRgb : null);
    const svg = document.createElementNS(SVG_NS, "svg");
    svg.setAttribute("xmlns", SVG_NS);
    svg.setAttribute("width", fmtNum(doc.width));
    svg.setAttribute("height", fmtNum(doc.height));
    svg.setAttribute("viewBox", "0 0 " + fmtNum(doc.viewportWidth) + " " + fmtNum(doc.viewportHeight));
    if (Math.abs(doc.alpha - 1) > 0.001) {
      svg.setAttribute("opacity", fmtNum(doc.alpha));
    }

    const defs = document.createElementNS(SVG_NS, "defs");
    let hasDefs = false;
    let idCounter = 0;

    const addGradient = (grad) => {
      hasDefs = true;
      idCounter += 1;
      const gid = "vd_grad_" + idCounter;
      let gEl;
      if (grad.kind.type === "radial") {
        gEl = document.createElementNS(SVG_NS, "radialGradient");
        gEl.setAttribute("cx", fmtNum(grad.kind.centerX));
        gEl.setAttribute("cy", fmtNum(grad.kind.centerY));
        gEl.setAttribute("r", fmtNum(grad.kind.radius));
      } else {
        gEl = document.createElementNS(SVG_NS, "linearGradient");
        gEl.setAttribute("x1", fmtNum(grad.kind.startX));
        gEl.setAttribute("y1", fmtNum(grad.kind.startY));
        gEl.setAttribute("x2", fmtNum(grad.kind.endX));
        gEl.setAttribute("y2", fmtNum(grad.kind.endY));
      }
      gEl.setAttribute("id", gid);
      gEl.setAttribute("gradientUnits", "userSpaceOnUse");
      for (const stop of grad.stops) {
        const sEl = document.createElementNS(SVG_NS, "stop");
        const c = parseAndroidColor(stop.color, fallbackColor);
        sEl.setAttribute("offset", fmtNum(stop.offset));
        sEl.setAttribute("stop-color", c.isNone ? "#000000" : c.hexRgb);
        if (Math.abs(c.alpha - 1) > 0.001) {
          sEl.setAttribute("stop-opacity", fmtNum(c.alpha));
        }
        gEl.appendChild(sEl);
      }
      defs.appendChild(gEl);
      return gid;
    };

    const appendNodes = (nodes, parentEl) => {
      let activeClipId = null;
      for (const node of nodes) {
        if (node.type === "clip-path") {
          if (node.pathData) {
            hasDefs = true;
            idCounter += 1;
            const cid = "vd_clip_" + idCounter;
            const clipEl = document.createElementNS(SVG_NS, "clipPath");
            clipEl.setAttribute("id", cid);
            const p = document.createElementNS(SVG_NS, "path");
            p.setAttribute("d", node.pathData);
            clipEl.appendChild(p);
            defs.appendChild(clipEl);
            activeClipId = cid;
          }
          continue;
        }
        if (node.type === "group") {
          const gEl = document.createElementNS(SVG_NS, "g");
          if (node.name) gEl.setAttribute("data-name", node.name);
          const tr = buildGroupTransform(node);
          if (tr) gEl.setAttribute("transform", tr);
          if (activeClipId) gEl.setAttribute("clip-path", "url(#" + activeClipId + ")");
          appendNodes(node.children, gEl);
          parentEl.appendChild(gEl);
          continue;
        }
        if (node.type === "path") {
          const pEl = document.createElementNS(SVG_NS, "path");
          if (node.name) pEl.setAttribute("data-name", node.name);
          pEl.setAttribute("d", node.pathData);

          if (node.fillGradient && !options.tintOverride) {
            const gid = addGradient(node.fillGradient);
            pEl.setAttribute("fill", "url(#" + gid + ")");
            if (Math.abs(node.fillAlpha - 1) > 0.001) {
              pEl.setAttribute("fill-opacity", fmtNum(node.fillAlpha));
            }
          } else if (node.fillColor || (node.fillGradient && options.tintOverride)) {
            const c = node.fillColor
              ? parseAndroidColor(node.fillColor, fallbackColor)
              : { hexRgb: activeTint || fallbackColor, alpha: 1, isNone: false };
            if (c.isNone) {
              pEl.setAttribute("fill", "none");
            } else {
              pEl.setAttribute("fill", activeTint || c.hexRgb);
              const combined = clamp(c.alpha * node.fillAlpha, 0, 1);
              if (Math.abs(combined - 1) > 0.001) {
                pEl.setAttribute("fill-opacity", fmtNum(combined));
              }
            }
          } else {
            pEl.setAttribute("fill", "none");
          }

          if (node.fillType && node.fillType.toLowerCase() === "evenodd") {
            pEl.setAttribute("fill-rule", "evenodd");
          }

          if (node.strokeGradient && !options.tintOverride) {
            const gid = addGradient(node.strokeGradient);
            pEl.setAttribute("stroke", "url(#" + gid + ")");
          } else if (node.strokeColor) {
            const c = parseAndroidColor(node.strokeColor, fallbackColor);
            if (!c.isNone) {
              pEl.setAttribute("stroke", activeTint || c.hexRgb);
              const combined = clamp(c.alpha * node.strokeAlpha, 0, 1);
              if (Math.abs(combined - 1) > 0.001) {
                pEl.setAttribute("stroke-opacity", fmtNum(combined));
              }
            }
          }

          if (node.strokeWidth > 0) pEl.setAttribute("stroke-width", fmtNum(node.strokeWidth));
          if (node.strokeLineCap) pEl.setAttribute("stroke-linecap", node.strokeLineCap);
          if (node.strokeLineJoin) pEl.setAttribute("stroke-linejoin", node.strokeLineJoin);
          if (node.strokeMiterLimit != null) {
            pEl.setAttribute("stroke-miterlimit", fmtNum(node.strokeMiterLimit));
          }

          const hasTrim =
            Math.abs(node.trimPathStart) > 1e-6 ||
            Math.abs(node.trimPathEnd - 1) > 1e-6 ||
            Math.abs(node.trimPathOffset) > 1e-6;
          if (hasTrim) {
            const len = Math.min(1, Math.abs(node.trimPathEnd - node.trimPathStart));
            const gap = Math.max(0, 1 - len);
            const rawOff = (node.trimPathStart + node.trimPathOffset) % 1;
            const normOff = rawOff < 0 ? rawOff + 1 : rawOff;
            pEl.setAttribute("pathLength", "1");
            pEl.setAttribute("stroke-dasharray", fmtNum(len) + " " + fmtNum(gap));
            pEl.setAttribute("stroke-dashoffset", fmtNum(-normOff));
          }

          if (activeClipId) pEl.setAttribute("clip-path", "url(#" + activeClipId + ")");
          parentEl.appendChild(pEl);
        }
      }
    };

    const contentRoot = document.createElementNS(SVG_NS, "g");
    appendNodes(doc.nodes, contentRoot);
    if (hasDefs) svg.appendChild(defs);
    while (contentRoot.firstChild) {
      svg.appendChild(contentRoot.firstChild);
    }
    return svg;
  }

  // -------------------------------------------------------------------------
  // 3. IR -> Standalone SVG XML string
  // -------------------------------------------------------------------------

  function vectorToSvgString(doc, opts) {
    const options = opts || {};
    const fallbackColor = options.tintOverride || options.fallbackColor || "#8899AA";
    const activeTint = options.tintOverride || null;
    const defsLines = [];
    const bodyLines = [];
    let idCounter = 0;

    const pushGradient = (grad) => {
      idCounter += 1;
      const gid = "grad_" + idCounter;
      if (grad.kind.type === "radial") {
        defsLines.push(
          '    <radialGradient id="' +
            gid +
            '" gradientUnits="userSpaceOnUse" cx="' +
            fmtNum(grad.kind.centerX) +
            '" cy="' +
            fmtNum(grad.kind.centerY) +
            '" r="' +
            fmtNum(grad.kind.radius) +
            '">'
        );
      } else {
        defsLines.push(
          '    <linearGradient id="' +
            gid +
            '" gradientUnits="userSpaceOnUse" x1="' +
            fmtNum(grad.kind.startX) +
            '" y1="' +
            fmtNum(grad.kind.startY) +
            '" x2="' +
            fmtNum(grad.kind.endX) +
            '" y2="' +
            fmtNum(grad.kind.endY) +
            '">'
        );
      }
      for (const stop of grad.stops) {
        const c = parseAndroidColor(stop.color, fallbackColor);
        const col = c.isNone ? "#000000" : c.hexRgb;
        const op = Math.abs(c.alpha - 1) > 0.001 ? ' stop-opacity="' + fmtNum(c.alpha) + '"' : "";
        defsLines.push('      <stop offset="' + fmtNum(stop.offset) + '" stop-color="' + col + '"' + op + "/>");
      }
      defsLines.push(grad.kind.type === "radial" ? "    </radialGradient>" : "    </linearGradient>");
      return gid;
    };

    const walk = (nodes, depth) => {
      const indent = "  ".repeat(depth);
      let activeClipId = null;
      for (const node of nodes) {
        if (node.type === "clip-path") {
          if (node.pathData) {
            idCounter += 1;
            const cid = "clip_" + idCounter;
            defsLines.push(
              '    <clipPath id="' + cid + '"><path d="' + escapeXmlAttr(node.pathData) + '"/></clipPath>'
            );
            activeClipId = cid;
          }
          continue;
        }
        if (node.type === "group") {
          let attrs = "";
          if (node.name) attrs += ' id="' + escapeXmlAttr(node.name) + '"';
          const tr = buildGroupTransform(node);
          if (tr) attrs += ' transform="' + tr + '"';
          if (activeClipId) attrs += ' clip-path="url(#' + activeClipId + ')"';
          bodyLines.push(indent + "<g" + attrs + ">");
          walk(node.children, depth + 1);
          bodyLines.push(indent + "</g>");
          continue;
        }
        if (node.type === "path") {
          let attrs = "";
          if (node.name) attrs += ' id="' + escapeXmlAttr(node.name) + '"';
          attrs += ' d="' + escapeXmlAttr(node.pathData) + '"';

          if (node.fillGradient && !activeTint) {
            const gid = pushGradient(node.fillGradient);
            attrs += ' fill="url(#' + gid + ')"';
            if (Math.abs(node.fillAlpha - 1) > 0.001) {
              attrs += ' fill-opacity="' + fmtNum(node.fillAlpha) + '"';
            }
          } else if (node.fillColor) {
            const c = parseAndroidColor(node.fillColor, fallbackColor);
            if (c.isNone) {
              attrs += ' fill="none"';
            } else {
              attrs += ' fill="' + (activeTint || c.hexRgb) + '"';
              const combined = clamp(c.alpha * node.fillAlpha, 0, 1);
              if (Math.abs(combined - 1) > 0.001) {
                attrs += ' fill-opacity="' + fmtNum(combined) + '"';
              }
            }
          } else {
            attrs += ' fill="none"';
          }

          if (node.fillType && node.fillType.toLowerCase() === "evenodd") {
            attrs += ' fill-rule="evenodd"';
          }

          if (node.strokeGradient && !activeTint) {
            const gid = pushGradient(node.strokeGradient);
            attrs += ' stroke="url(#' + gid + ')"';
          } else if (node.strokeColor) {
            const c = parseAndroidColor(node.strokeColor, fallbackColor);
            if (!c.isNone) {
              attrs += ' stroke="' + (activeTint || c.hexRgb) + '"';
              const combined = clamp(c.alpha * node.strokeAlpha, 0, 1);
              if (Math.abs(combined - 1) > 0.001) {
                attrs += ' stroke-opacity="' + fmtNum(combined) + '"';
              }
            }
          }
          if (node.strokeWidth > 0) attrs += ' stroke-width="' + fmtNum(node.strokeWidth) + '"';
          if (node.strokeLineCap) attrs += ' stroke-linecap="' + escapeXmlAttr(node.strokeLineCap) + '"';
          if (node.strokeLineJoin) attrs += ' stroke-linejoin="' + escapeXmlAttr(node.strokeLineJoin) + '"';
          if (node.strokeMiterLimit != null) {
            attrs += ' stroke-miterlimit="' + fmtNum(node.strokeMiterLimit) + '"';
          }

          const hasTrim =
            Math.abs(node.trimPathStart) > 1e-6 ||
            Math.abs(node.trimPathEnd - 1) > 1e-6 ||
            Math.abs(node.trimPathOffset) > 1e-6;
          if (hasTrim) {
            const len = Math.min(1, Math.abs(node.trimPathEnd - node.trimPathStart));
            const gap = Math.max(0, 1 - len);
            const rawOff = (node.trimPathStart + node.trimPathOffset) % 1;
            const normOff = rawOff < 0 ? rawOff + 1 : rawOff;
            attrs +=
              ' pathLength="1" stroke-dasharray="' +
              fmtNum(len) +
              " " +
              fmtNum(gap) +
              '" stroke-dashoffset="' +
              fmtNum(-normOff) +
              '"';
          }
          if (activeClipId) attrs += ' clip-path="url(#' + activeClipId + ')"';
          bodyLines.push(indent + "<path" + attrs + "/>");
        }
      }
    };

    walk(doc.nodes, 1);
    const opAttr = Math.abs(doc.alpha - 1) > 0.001 ? ' opacity="' + fmtNum(doc.alpha) + '"' : "";
    const out = [
      '<svg xmlns="http://www.w3.org/2000/svg" width="' +
        fmtNum(doc.width) +
        '" height="' +
        fmtNum(doc.height) +
        '" viewBox="0 0 ' +
        fmtNum(doc.viewportWidth) +
        " " +
        fmtNum(doc.viewportHeight) +
        '"' +
        opAttr +
        ">",
    ];
    if (defsLines.length > 0) {
      out.push("  <defs>");
      for (const l of defsLines) out.push(l);
      out.push("  </defs>");
    }
    for (const l of bodyLines) out.push(l);
    out.push("</svg>");
    return out.join("\n") + "\n";
  }

  // -------------------------------------------------------------------------
  // 4. SVG -> IR -> Android VectorDrawable XML
  // -------------------------------------------------------------------------

  function mergeInlineStyle(attrs) {
    const merged = Object.assign({}, attrs);
    if (merged.style) {
      for (const part of String(merged.style).split(";")) {
        const idx = part.indexOf(":");
        if (idx > 0) {
          const k = part.slice(0, idx).trim();
          const v = part.slice(idx + 1).trim();
          if (k && v) merged[k] = v;
        }
      }
    }
    return merged;
  }

  function extractUrlId(raw) {
    const m = /^url\(\s*['"]?#([^'")\s]+)['"]?\s*\)$/i.exec(String(raw || "").trim());
    return m ? m[1] : null;
  }

  function svgShapeToPath(tag, attrs) {
    const t = tag.toLowerCase();
    if (t === "path") {
      const d = String(attrs.d || "").trim();
      return d || null;
    }
    if (t === "rect") {
      const x = parseDimension(attrs.x) || 0;
      const y = parseDimension(attrs.y) || 0;
      const w = parseDimension(attrs.width) || 0;
      const h = parseDimension(attrs.height) || 0;
      if (w <= 0 || h <= 0) return null;
      const rxRaw = parseDimension(attrs.rx);
      const ryRaw = parseDimension(attrs.ry);
      const rx = clamp(rxRaw != null ? rxRaw : (ryRaw || 0), 0, w * 0.5);
      const ry = clamp(ryRaw != null ? ryRaw : (rxRaw || 0), 0, h * 0.5);
      if (rx <= 1e-6 || ry <= 1e-6) {
        return "M" + fmtNum(x) + "," + fmtNum(y) + "h" + fmtNum(w) + "v" + fmtNum(h) + "h" + fmtNum(-w) + "Z";
      }
      return (
        "M" + fmtNum(x + rx) + "," + fmtNum(y) +
        "h" + fmtNum(w - 2 * rx) +
        "a" + fmtNum(rx) + "," + fmtNum(ry) + " 0 0 1 " + fmtNum(rx) + "," + fmtNum(ry) +
        "v" + fmtNum(h - 2 * ry) +
        "a" + fmtNum(rx) + "," + fmtNum(ry) + " 0 0 1 " + fmtNum(-rx) + "," + fmtNum(ry) +
        "h" + fmtNum(-(w - 2 * rx)) +
        "a" + fmtNum(rx) + "," + fmtNum(ry) + " 0 0 1 " + fmtNum(-rx) + "," + fmtNum(-ry) +
        "v" + fmtNum(-(h - 2 * ry)) +
        "a" + fmtNum(rx) + "," + fmtNum(ry) + " 0 0 1 " + fmtNum(rx) + "," + fmtNum(-ry) +
        "Z"
      );
    }
    if (t === "circle") {
      const cx = parseDimension(attrs.cx) || 0;
      const cy = parseDimension(attrs.cy) || 0;
      const r = parseDimension(attrs.r) || 0;
      if (r <= 0) return null;
      return (
        "M" + fmtNum(cx - r) + "," + fmtNum(cy) +
        "a" + fmtNum(r) + "," + fmtNum(r) + " 0 1,0 " + fmtNum(2 * r) + ",0" +
        "a" + fmtNum(r) + "," + fmtNum(r) + " 0 1,0 " + fmtNum(-2 * r) + ",0Z"
      );
    }
    if (t === "ellipse") {
      const cx = parseDimension(attrs.cx) || 0;
      const cy = parseDimension(attrs.cy) || 0;
      const rx = parseDimension(attrs.rx) || 0;
      const ry = parseDimension(attrs.ry) || 0;
      if (rx <= 0 || ry <= 0) return null;
      return (
        "M" + fmtNum(cx - rx) + "," + fmtNum(cy) +
        "a" + fmtNum(rx) + "," + fmtNum(ry) + " 0 1,0 " + fmtNum(2 * rx) + ",0" +
        "a" + fmtNum(rx) + "," + fmtNum(ry) + " 0 1,0 " + fmtNum(-2 * rx) + ",0Z"
      );
    }
    if (t === "line") {
      const x1 = parseDimension(attrs.x1) || 0;
      const y1 = parseDimension(attrs.y1) || 0;
      const x2 = parseDimension(attrs.x2) || 0;
      const y2 = parseDimension(attrs.y2) || 0;
      return "M" + fmtNum(x1) + "," + fmtNum(y1) + "L" + fmtNum(x2) + "," + fmtNum(y2);
    }
    if (t === "polyline" || t === "polygon") {
      const nums = parseNumberList(attrs.points);
      if (nums.length < 4) return null;
      let d = "M" + fmtNum(nums[0]) + "," + fmtNum(nums[1]);
      for (let i = 2; i + 1 < nums.length; i += 2) {
        d += "L" + fmtNum(nums[i]) + "," + fmtNum(nums[i + 1]);
      }
      if (t === "polygon") d += "Z";
      return d;
    }
    return null;
  }

  function makeDefaultGroup() {
    return {
      type: "group",
      name: null,
      rotation: 0,
      pivotX: 0,
      pivotY: 0,
      scaleX: 1,
      scaleY: 1,
      translateX: 0,
      translateY: 0,
      children: [],
    };
  }

  function parseSvgTransforms(raw, warnings) {
    const groups = [];
    const re = /([a-zA-Z]+)\s*\(([^)]*)\)/g;
    let m;
    while ((m = re.exec(String(raw || ""))) !== null) {
      const fn = m[1].toLowerCase();
      const args = parseNumberList(m[2]);
      if (fn === "translate" && args.length >= 1) {
        const g = makeDefaultGroup();
        g.translateX = args[0];
        g.translateY = args[1] != null ? args[1] : 0;
        groups.push(g);
      } else if (fn === "scale" && args.length >= 1) {
        const g = makeDefaultGroup();
        g.scaleX = args[0];
        g.scaleY = args[1] != null ? args[1] : args[0];
        groups.push(g);
      } else if (fn === "rotate" && args.length >= 1) {
        const g = makeDefaultGroup();
        g.rotation = args[0];
        g.pivotX = args[1] != null ? args[1] : 0;
        g.pivotY = args[2] != null ? args[2] : 0;
        groups.push(g);
      } else if (fn === "matrix" && args.length >= 6) {
        const [a, b, c, d, e, f] = args;
        const scaleX = Math.hypot(a, b);
        const det = a * d - b * c;
        const scaleY = det < 0 ? -Math.hypot(c, d) : Math.hypot(c, d);
        const rotation = (Math.atan2(b, a) * 180) / Math.PI;
        if (Math.abs(a * c + b * d) > 1e-2) {
          warnings.push("SVG matrix() contains skew which Android <group> cannot represent natively.");
        }
        const g = makeDefaultGroup();
        g.translateX = e;
        g.translateY = f;
        g.rotation = rotation;
        g.scaleX = scaleX > 1e-6 ? scaleX : 1;
        g.scaleY = Math.abs(scaleY) > 1e-6 ? scaleY : 1;
        groups.push(g);
      } else {
        warnings.push("SVG transform " + fn + "() is not natively supported by Android <group>.");
      }
    }
    return groups;
  }

  function parseSvg(svgText) {
    const trimmed = String(svgText || "").trim();
    if (!trimmed) {
      return { ok: false, kind: "empty", message: "SVG input is empty." };
    }
    const parsed = parseXmlToTree(trimmed);
    if (parsed.error) {
      return { ok: false, kind: "syntax", message: parsed.error };
    }
    const rootEl = parsed.root;
    if (rootEl.localName.toLowerCase() !== "svg") {
      return {
        ok: false,
        kind: "not-svg",
        rootTag: rootEl.localName,
        message: "Expected <svg> root element, found <" + rootEl.localName + ">.",
      };
    }

    const rootAttrs = mergeInlineStyle(rootEl.attrs);
    const vbNums = parseNumberList(rootAttrs.viewBox);
    const attrW = parseDimension(rootAttrs.width);
    const attrH = parseDimension(rootAttrs.height);
    let minX = 0;
    let minY = 0;
    let vw = attrW || 24;
    let vh = attrH || 24;
    if (vbNums.length >= 4 && vbNums[2] > 0 && vbNums[3] > 0) {
      minX = vbNums[0];
      minY = vbNums[1];
      vw = vbNums[2];
      vh = vbNums[3];
    }
    const width = attrW && attrW > 0 ? attrW : vw;
    const height = attrH && attrH > 0 ? attrH : vh;
    const alpha = parseAlphaValue(rootAttrs.opacity) ?? 1;

    const warnings = [];
    const gradients = {};
    const clipPaths = {};

    const parseGradCoord = (raw, axisLen, defVal) => {
      if (raw == null) return defVal;
      const s = String(raw).trim();
      if (s.endsWith("%")) {
        const p = Number(s.slice(0, -1).trim());
        return Number.isFinite(p) ? (p / 100) * axisLen : defVal;
      }
      const n = parseDimension(s);
      return n != null ? n : defVal;
    };

    const collectDefs = (el) => {
      for (const child of el.children) {
        const t = child.localName.toLowerCase();
        if (t === "defs") {
          collectDefs(child);
        } else if (t === "lineargradient" || t === "radialgradient") {
          const a = mergeInlineStyle(child.attrs);
          const id = a.id;
          if (!id) continue;
          const stops = [];
          for (const st of child.children) {
            if (st.localName.toLowerCase() !== "stop") continue;
            const sa = mergeInlineStyle(st.attrs);
            const offset = parseAlphaValue(sa.offset) ?? 0;
            const col = parseSvgColor(sa["stop-color"] || "#000000");
            const so = parseAlphaValue(sa["stop-opacity"]) ?? 1;
            const hex = col.isNone ? "#000000" : col.hexRgb;
            stops.push({ offset, color: toAndroidArgb(hex, clamp(col.alpha * so, 0, 1)) });
          }
          if (!stops.length) continue;
          if (t === "lineargradient") {
            gradients[id] = {
              kind: {
                type: "linear",
                startX: parseGradCoord(a.x1, vw, 0),
                startY: parseGradCoord(a.y1, vh, 0),
                endX: parseGradCoord(a.x2, vw, vw),
                endY: parseGradCoord(a.y2, vh, 0),
              },
              stops,
            };
          } else {
            gradients[id] = {
              kind: {
                type: "radial",
                centerX: parseGradCoord(a.cx, vw, vw * 0.5),
                centerY: parseGradCoord(a.cy, vh, vh * 0.5),
                radius: parseGradCoord(a.r, Math.max(vw, vh), Math.max(vw, vh) * 0.5),
              },
              stops,
            };
          }
        } else if (t === "clippath") {
          const id = child.attrs.id;
          if (!id) continue;
          for (const sub of child.children) {
            const d = svgShapeToPath(sub.localName, mergeInlineStyle(sub.attrs));
            if (d) {
              clipPaths[id] = d;
              break;
            }
          }
        }
      }
    };
    collectDefs(rootEl);

    const defaultPaint = {
      fill: "#000000",
      fillOpacity: 1,
      fillRule: null,
      stroke: null,
      strokeWidth: 1,
      strokeOpacity: 1,
      strokeLineCap: null,
      strokeLineJoin: null,
      strokeMiterLimit: null,
      opacity: 1,
    };

    const applyPaint = (parent, attrs) => {
      const next = Object.assign({}, parent);
      if (attrs.fill != null) next.fill = attrs.fill;
      if (attrs["fill-opacity"] != null) {
        const v = parseAlphaValue(attrs["fill-opacity"]);
        if (v != null) next.fillOpacity = v;
      }
      if (attrs["fill-rule"] != null) next.fillRule = attrs["fill-rule"];
      if (attrs.stroke != null) next.stroke = attrs.stroke;
      if (attrs["stroke-width"] != null) {
        const sw = parseDimension(attrs["stroke-width"]);
        if (sw != null) next.strokeWidth = sw;
      }
      if (attrs["stroke-opacity"] != null) {
        const v = parseAlphaValue(attrs["stroke-opacity"]);
        if (v != null) next.strokeOpacity = v;
      }
      if (attrs["stroke-linecap"] != null) next.strokeLineCap = attrs["stroke-linecap"];
      if (attrs["stroke-linejoin"] != null) next.strokeLineJoin = attrs["stroke-linejoin"];
      if (attrs["stroke-miterlimit"] != null) {
        const ml = parseNumber(attrs["stroke-miterlimit"], null);
        if (ml != null) next.strokeMiterLimit = ml;
      }
      if (attrs.opacity != null) {
        const op = parseAlphaValue(attrs.opacity);
        if (op != null) next.opacity = clamp(next.opacity * op, 0, 1);
      }
      return next;
    };

    const rootPaint = applyPaint(defaultPaint, rootAttrs);

    const walkSvg = (children, parentPaint) => {
      const out = [];
      for (const el of children) {
        const t = el.localName.toLowerCase();
        if (t === "defs" || t === "title" || t === "desc" || t === "metadata") continue;
        if (t === "style" || t === "text" || t === "filter" || t === "image" || t === "use" || t === "mask") {
          warnings.push("SVG <" + t + "> is not supported by Android VectorDrawable and was skipped.");
          continue;
        }
        const attrs = mergeInlineStyle(el.attrs);
        const paint = applyPaint(parentPaint, attrs);

        if (t === "g") {
          const groups = attrs.transform ? parseSvgTransforms(attrs.transform, warnings) : [];
          if (attrs.id) {
            if (groups.length) groups[0].name = attrs.id;
            else {
              const g = makeDefaultGroup();
              g.name = attrs.id;
              groups.push(g);
            }
          }
          const innerNodes = [];
          const clipId = extractUrlId(attrs["clip-path"]);
          if (clipId && clipPaths[clipId]) {
            if (!groups.length) groups.push(makeDefaultGroup());
            innerNodes.push({ type: "clip-path", name: clipId, pathData: clipPaths[clipId] });
          }
          for (const childNode of walkSvg(el.children, paint)) innerNodes.push(childNode);

          if (!groups.length) {
            for (const n of innerNodes) out.push(n);
          } else {
            let cur = innerNodes;
            for (let i = groups.length - 1; i >= 0; i--) {
              groups[i].children = cur;
              cur = [groups[i]];
            }
            for (const n of cur) out.push(n);
          }
          continue;
        }

        const pathData = svgShapeToPath(t, attrs);
        if (pathData) {
          const pathNode = {
            type: "path",
            name: attrs.id || null,
            pathData,
            fillColor: null,
            fillGradient: null,
            fillAlpha: 1,
            strokeColor: null,
            strokeGradient: null,
            strokeWidth: 0,
            strokeAlpha: 1,
            strokeLineCap: null,
            strokeLineJoin: null,
            strokeMiterLimit: null,
            fillType: paint.fillRule && paint.fillRule.toLowerCase() === "evenodd" ? "evenOdd" : null,
            trimPathStart: 0,
            trimPathEnd: 1,
            trimPathOffset: 0,
          };

          if (t !== "line" && paint.fill) {
            const gid = extractUrlId(paint.fill);
            if (gid) {
              if (gradients[gid]) {
                pathNode.fillGradient = gradients[gid];
                pathNode.fillAlpha = clamp(paint.fillOpacity * paint.opacity, 0, 1);
              } else {
                warnings.push("Unresolved SVG fill gradient url(#" + gid + ").");
              }
            } else {
              const c = parseSvgColor(paint.fill);
              if (!c.isNone) {
                pathNode.fillColor = c.hexRgb;
                pathNode.fillAlpha = clamp(c.alpha * paint.fillOpacity * paint.opacity, 0, 1);
              }
            }
          }

          if (paint.stroke) {
            const gid = extractUrlId(paint.stroke);
            if (gid) {
              if (gradients[gid]) {
                pathNode.strokeGradient = gradients[gid];
                pathNode.strokeWidth = paint.strokeWidth;
                pathNode.strokeAlpha = clamp(paint.strokeOpacity * paint.opacity, 0, 1);
              } else {
                warnings.push("Unresolved SVG stroke gradient url(#" + gid + ").");
              }
            } else {
              const c = parseSvgColor(paint.stroke);
              if (!c.isNone) {
                pathNode.strokeColor = c.hexRgb;
                pathNode.strokeWidth = paint.strokeWidth;
                pathNode.strokeAlpha = clamp(c.alpha * paint.strokeOpacity * paint.opacity, 0, 1);
              }
            }
          }

          if (pathNode.strokeColor || pathNode.strokeGradient) {
            const cap = paint.strokeLineCap ? paint.strokeLineCap.toLowerCase() : null;
            if (cap === "butt" || cap === "round" || cap === "square") pathNode.strokeLineCap = cap;
            const join = paint.strokeLineJoin ? paint.strokeLineJoin.toLowerCase() : null;
            if (join === "miter" || join === "round" || join === "bevel") pathNode.strokeLineJoin = join;
            if (paint.strokeMiterLimit != null) pathNode.strokeMiterLimit = paint.strokeMiterLimit;
          }

          let wrapped = pathNode;
          const clipId = extractUrlId(attrs["clip-path"]);
          if (clipId && clipPaths[clipId]) {
            const cg = makeDefaultGroup();
            cg.children = [{ type: "clip-path", name: clipId, pathData: clipPaths[clipId] }, wrapped];
            wrapped = cg;
          }
          const elemGroups = attrs.transform ? parseSvgTransforms(attrs.transform, warnings) : [];
          for (let i = elemGroups.length - 1; i >= 0; i--) {
            elemGroups[i].children = [wrapped];
            wrapped = elemGroups[i];
          }
          out.push(wrapped);
        } else {
          warnings.push("Ignored unsupported SVG element <" + el.localName + ">.");
        }
      }
      return out;
    };

    let nodes = walkSvg(rootEl.children, rootPaint);
    if (Math.abs(minX) > 1e-6 || Math.abs(minY) > 1e-6) {
      const offsetGroup = makeDefaultGroup();
      offsetGroup.translateX = -minX;
      offsetGroup.translateY = -minY;
      offsetGroup.children = nodes;
      nodes = [offsetGroup];
    }

    return {
      ok: true,
      doc: {
        width,
        height,
        viewportWidth: vw,
        viewportHeight: vh,
        alpha,
        tint: null,
        autoMirrored: false,
        nodes,
        warnings,
      },
    };
  }

  function vectorToAndroidXml(doc) {
    const usesAapt = (nodes) =>
      nodes.some((n) =>
        n.type === "path"
          ? Boolean(n.fillGradient || n.strokeGradient)
          : n.type === "group"
            ? usesAapt(n.children)
            : false
      );

    const lines = ['<vector xmlns:android="http://schemas.android.com/apk/res/android"'];
    if (usesAapt(doc.nodes)) {
      lines.push('    xmlns:aapt="http://schemas.android.com/aapt"');
    }
    lines.push('    android:width="' + fmtNum(doc.width) + 'dp"');
    lines.push('    android:height="' + fmtNum(doc.height) + 'dp"');
    lines.push('    android:viewportWidth="' + fmtNum(doc.viewportWidth) + '"');
    let lastHeader = '    android:viewportHeight="' + fmtNum(doc.viewportHeight) + '"';
    if (Math.abs(doc.alpha - 1) > 0.001) {
      lines.push(lastHeader);
      lastHeader = '    android:alpha="' + fmtNum(doc.alpha) + '"';
    }
    if (doc.tint) {
      lines.push(lastHeader);
      lastHeader = '    android:tint="' + escapeXmlAttr(doc.tint) + '"';
    }
    if (doc.autoMirrored) {
      lines.push(lastHeader);
      lastHeader = '    android:autoMirrored="true"';
    }
    lines.push(lastHeader + ">");

    const writeGradient = (attrName, grad, depth) => {
      const ind = "    ".repeat(depth);
      lines.push(ind + '<aapt:attr name="' + attrName + '">');
      lines.push(ind + "    <gradient");
      if (grad.kind.type === "radial") {
        lines.push(ind + '        android:type="radial"');
        lines.push(ind + '        android:centerX="' + fmtNum(grad.kind.centerX) + '"');
        lines.push(ind + '        android:centerY="' + fmtNum(grad.kind.centerY) + '"');
        lines.push(ind + '        android:gradientRadius="' + fmtNum(grad.kind.radius) + '">');
      } else {
        lines.push(ind + '        android:type="linear"');
        lines.push(ind + '        android:startX="' + fmtNum(grad.kind.startX) + '"');
        lines.push(ind + '        android:startY="' + fmtNum(grad.kind.startY) + '"');
        lines.push(ind + '        android:endX="' + fmtNum(grad.kind.endX) + '"');
        lines.push(ind + '        android:endY="' + fmtNum(grad.kind.endY) + '">');
      }
      for (const stop of grad.stops) {
        lines.push(
          ind +
            '        <item android:offset="' +
            fmtNum(stop.offset) +
            '" android:color="' +
            escapeXmlAttr(stop.color) +
            '" />'
        );
      }
      lines.push(ind + "    </gradient>");
      lines.push(ind + "</aapt:attr>");
    };

    const writeNodes = (nodes, depth) => {
      const ind = "    ".repeat(depth);
      for (const n of nodes) {
        if (n.type === "clip-path") {
          lines.push(ind + "<clip-path");
          if (n.name) lines.push(ind + '    android:name="' + escapeXmlAttr(n.name) + '"');
          lines.push(ind + '    android:pathData="' + escapeXmlAttr(n.pathData) + '" />');
          continue;
        }
        if (n.type === "group") {
          const attrs = [];
          if (n.name) attrs.push('android:name="' + escapeXmlAttr(n.name) + '"');
          if (Math.abs(n.rotation) > 1e-6) attrs.push('android:rotation="' + fmtNum(n.rotation) + '"');
          if (Math.abs(n.pivotX) > 1e-6) attrs.push('android:pivotX="' + fmtNum(n.pivotX) + '"');
          if (Math.abs(n.pivotY) > 1e-6) attrs.push('android:pivotY="' + fmtNum(n.pivotY) + '"');
          if (Math.abs(n.scaleX - 1) > 1e-6) attrs.push('android:scaleX="' + fmtNum(n.scaleX) + '"');
          if (Math.abs(n.scaleY - 1) > 1e-6) attrs.push('android:scaleY="' + fmtNum(n.scaleY) + '"');
          if (Math.abs(n.translateX) > 1e-6) attrs.push('android:translateX="' + fmtNum(n.translateX) + '"');
          if (Math.abs(n.translateY) > 1e-6) attrs.push('android:translateY="' + fmtNum(n.translateY) + '"');
          if (!attrs.length) {
            lines.push(ind + "<group>");
          } else {
            lines.push(ind + "<group");
            attrs.forEach((a, idx) => {
              lines.push(ind + "    " + a + (idx + 1 === attrs.length ? ">" : ""));
            });
          }
          writeNodes(n.children, depth + 1);
          lines.push(ind + "</group>");
          continue;
        }
        if (n.type === "path") {
          const attrs = [];
          if (n.name) attrs.push('android:name="' + escapeXmlAttr(n.name) + '"');
          attrs.push('android:pathData="' + escapeXmlAttr(n.pathData) + '"');
          if (!n.fillGradient && n.fillColor) {
            attrs.push('android:fillColor="' + escapeXmlAttr(n.fillColor) + '"');
          }
          if (Math.abs(n.fillAlpha - 1) > 0.001 && (n.fillColor || n.fillGradient)) {
            attrs.push('android:fillAlpha="' + fmtNum(n.fillAlpha) + '"');
          }
          if (n.fillType) attrs.push('android:fillType="' + escapeXmlAttr(n.fillType) + '"');
          if (!n.strokeGradient && n.strokeColor) {
            attrs.push('android:strokeColor="' + escapeXmlAttr(n.strokeColor) + '"');
          }
          if (n.strokeWidth > 0 && (n.strokeColor || n.strokeGradient)) {
            attrs.push('android:strokeWidth="' + fmtNum(n.strokeWidth) + '"');
          }
          if (Math.abs(n.strokeAlpha - 1) > 0.001 && (n.strokeColor || n.strokeGradient)) {
            attrs.push('android:strokeAlpha="' + fmtNum(n.strokeAlpha) + '"');
          }
          if (n.strokeLineCap) attrs.push('android:strokeLineCap="' + escapeXmlAttr(n.strokeLineCap) + '"');
          if (n.strokeLineJoin) attrs.push('android:strokeLineJoin="' + escapeXmlAttr(n.strokeLineJoin) + '"');
          if (n.strokeMiterLimit != null) {
            attrs.push('android:strokeMiterLimit="' + fmtNum(n.strokeMiterLimit) + '"');
          }
          if (Math.abs(n.trimPathStart) > 1e-6) {
            attrs.push('android:trimPathStart="' + fmtNum(n.trimPathStart) + '"');
          }
          if (Math.abs(n.trimPathEnd - 1) > 1e-6) {
            attrs.push('android:trimPathEnd="' + fmtNum(n.trimPathEnd) + '"');
          }
          if (Math.abs(n.trimPathOffset) > 1e-6) {
            attrs.push('android:trimPathOffset="' + fmtNum(n.trimPathOffset) + '"');
          }
          const hasChildren = Boolean(n.fillGradient || n.strokeGradient);
          lines.push(ind + "<path");
          attrs.forEach((a, idx) => {
            const end = idx + 1 === attrs.length ? (hasChildren ? ">" : " />") : "";
            lines.push(ind + "    " + a + end);
          });
          if (n.fillGradient) writeGradient("android:fillColor", n.fillGradient, depth + 1);
          if (n.strokeGradient) writeGradient("android:strokeColor", n.strokeGradient, depth + 1);
          if (hasChildren) lines.push(ind + "</path>");
        }
      }
    };

    writeNodes(doc.nodes, 1);
    lines.push("</vector>");
    return lines.join("\n") + "\n";
  }

  const api = {
    parseAndroidColor,
    parseSvgColor,
    parseVectorDrawable,
    parseSvg,
    buildSvgElement,
    vectorToSvgString,
    vectorToAndroidXml,
    countNodes,
    sanitizeAndroidDrawableName,
    fmtNum,
  };

  if (typeof module !== "undefined" && module.exports) {
    module.exports = api;
  } else {
    root.VectorConverter = api;
  }
})(typeof window !== "undefined" ? window : globalThis);
