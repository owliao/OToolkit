(function (root, factory) {
  const api = factory();
  if (typeof module === "object" && module.exports) {
    module.exports = api;
  }
  if (root && typeof root === "object") {
    root.ApkParser = api;
  }
})(typeof globalThis !== "undefined" ? globalThis : window, function () {
  "use strict";

  const MAX_CHUNK = 1024 * 1024; // OpenIDEA document.readRange limit: 1 MiB
  const SIG_EOCD = 0x06054b50;
  const SIG_ZIP64_LOCATOR = 0x07064b50;
  const SIG_ZIP64_EOCD = 0x06064b50;
  const SIG_CD_HEADER = 0x02014b50;
  const SIG_LOCAL_HEADER = 0x04034b50;

  const APK_SIG_MAGIC = "APK Sig Block 42";
  const SIG_ID_V2 = 0x7109871a;
  const SIG_ID_V3 = 0xf05368c0;
  const SIG_ID_V3_1 = 0x1b93ad61;

  const CHUNK_XML = 0x0003;
  const CHUNK_STRING_POOL = 0x0001;
  const CHUNK_RESOURCE_MAP = 0x0180;
  const CHUNK_START_NS = 0x0100;
  const CHUNK_END_NS = 0x0101;
  const CHUNK_START_ELEMENT = 0x0102;
  const CHUNK_END_ELEMENT = 0x0103;
  const CHUNK_CDATA = 0x0104;

  // Fallback Android framework attribute resource IDs when string pool names are stripped.
  const ANDROID_ATTR_IDS = {
    0x01010003: "name",
    0x01010001: "label",
    0x01010002: "icon",
    0x0101000f: "debuggable",
    0x01010010: "exported",
    0x0101020c: "minSdkVersion",
    0x0101021b: "versionCode",
    0x0101021c: "versionName",
    0x01010270: "targetSdkVersion",
    0x01010280: "allowBackup",
    0x01010572: "compileSdkVersion",
    0x01010573: "compileSdkVersionCodename",
  };

  const textDecoderUtf8 = new TextDecoder("utf-8");

  function u16(view, offset) {
    return view.getUint16(offset, true);
  }

  function u32(view, offset) {
    return view.getUint32(offset, true);
  }

  function i32(view, offset) {
    return view.getInt32(offset, true);
  }

  function u64Safe(view, offset) {
    const lo = view.getUint32(offset, true);
    const hi = view.getUint32(offset + 4, true);
    return hi * 4294967296 + lo;
  }

  async function readChunked(readRange, offset, length) {
    if (length <= 0) return new Uint8Array(0);
    if (length <= MAX_CHUNK) {
      const part = await readRange(offset, length);
      return part instanceof Uint8Array ? part : new Uint8Array(part);
    }
    const out = new Uint8Array(length);
    let pos = 0;
    while (pos < length) {
      const step = Math.min(MAX_CHUNK, length - pos);
      const raw = await readRange(offset + pos, step);
      const bytes = raw instanceof Uint8Array ? raw : new Uint8Array(raw);
      out.set(bytes.subarray(0, step), pos);
      pos += bytes.length || step;
      if (bytes.length === 0) break;
    }
    return out;
  }

  async function parseZipCentralDirectory(readRange, fileSize) {
    if (fileSize < 22) {
      throw new Error("File is too small to be a valid APK/ZIP archive.");
    }
    const tailLen = Math.min(fileSize, 65557);
    const tailOffset = fileSize - tailLen;
    const tail = await readChunked(readRange, tailOffset, tailLen);
    const tailView = new DataView(tail.buffer, tail.byteOffset, tail.byteLength);

    let eocdPos = -1;
    for (let i = tail.byteLength - 22; i >= 0; i--) {
      if (u32(tailView, i) === SIG_EOCD) {
        const commentLen = u16(tailView, i + 20);
        if (i + 22 + commentLen === tail.byteLength) {
          eocdPos = i;
          break;
        }
      }
    }
    if (eocdPos < 0) {
      throw new Error("End of Central Directory (EOCD) not found — not a valid APK/ZIP file.");
    }

    let cdCount = u16(tailView, eocdPos + 10);
    let cdSize = u32(tailView, eocdPos + 12);
    let cdOffset = u32(tailView, eocdPos + 16);

    // Handle ZIP64 EOCD if 32-bit fields overflowed
    if (
      (cdCount === 0xffff || cdSize === 0xffffffff || cdOffset === 0xffffffff) &&
      eocdPos >= 20 &&
      u32(tailView, eocdPos - 20) === SIG_ZIP64_LOCATOR
    ) {
      const z64Offset = u64Safe(tailView, eocdPos - 12);
      if (z64Offset + 56 <= fileSize) {
        const z64Bytes = await readChunked(readRange, z64Offset, 56);
        const z64View = new DataView(z64Bytes.buffer, z64Bytes.byteOffset, z64Bytes.byteLength);
        if (u32(z64View, 0) === SIG_ZIP64_EOCD) {
          cdCount = u64Safe(z64View, 32);
          cdSize = u64Safe(z64View, 40);
          cdOffset = u64Safe(z64View, 48);
        }
      }
    }

    if (cdOffset + cdSize > fileSize || cdSize > 64 * 1024 * 1024) {
      throw new Error("Invalid ZIP Central Directory bounds.");
    }

    const cdBytes = await readChunked(readRange, cdOffset, cdSize);
    const cdView = new DataView(cdBytes.buffer, cdBytes.byteOffset, cdBytes.byteLength);

    const entries = [];
    let p = 0;
    while (p + 46 <= cdBytes.byteLength) {
      if (u32(cdView, p) !== SIG_CD_HEADER) break;
      const method = u16(cdView, p + 10);
      let compressedSize = u32(cdView, p + 20);
      let uncompressedSize = u32(cdView, p + 24);
      const nameLen = u16(cdView, p + 28);
      const extraLen = u16(cdView, p + 30);
      const commentLen = u16(cdView, p + 32);
      let localHeaderOffset = u32(cdView, p + 42);

      const nameStart = p + 46;
      const nameEnd = nameStart + nameLen;
      if (nameEnd > cdBytes.byteLength) break;
      const name = textDecoderUtf8.decode(cdBytes.subarray(nameStart, nameEnd));

      // Parse ZIP64 extended info extra field if needed
      if (
        (compressedSize === 0xffffffff ||
          uncompressedSize === 0xffffffff ||
          localHeaderOffset === 0xffffffff) &&
        extraLen > 0
      ) {
        let ep = nameEnd;
        const extraEnd = Math.min(nameEnd + extraLen, cdBytes.byteLength);
        while (ep + 4 <= extraEnd) {
          const eid = u16(cdView, ep);
          const esize = u16(cdView, ep + 2);
          if (eid === 0x0001 && ep + 4 + esize <= extraEnd) {
            let fp = ep + 4;
            if (uncompressedSize === 0xffffffff && fp + 8 <= ep + 4 + esize) {
              uncompressedSize = u64Safe(cdView, fp);
              fp += 8;
            }
            if (compressedSize === 0xffffffff && fp + 8 <= ep + 4 + esize) {
              compressedSize = u64Safe(cdView, fp);
              fp += 8;
            }
            if (localHeaderOffset === 0xffffffff && fp + 8 <= ep + 4 + esize) {
              localHeaderOffset = u64Safe(cdView, fp);
            }
            break;
          }
          ep += 4 + esize;
        }
      }

      if (!name.endsWith("/")) {
        entries.push({
          name,
          method,
          compressedSize,
          uncompressedSize,
          localHeaderOffset,
        });
      }
      p = nameEnd + extraLen + commentLen;
    }

    return { entries, cdOffset, cdSize, declaredCount: cdCount };
  }

  async function detectApkSigningSchemes(readRange, cdOffset, entries) {
    const schemes = { v1: false, v2: false, v3: false, v3_1: false };
    for (const e of entries) {
      const upper = e.name.toUpperCase();
      if (
        upper.startsWith("META-INF/") &&
        (upper.endsWith(".RSA") || upper.endsWith(".DSA") || upper.endsWith(".EC"))
      ) {
        schemes.v1 = true;
        break;
      }
    }

    if (cdOffset < 32) return schemes;
    try {
      const footer = await readChunked(readRange, cdOffset - 24, 24);
      const magic = textDecoderUtf8.decode(footer.subarray(8, 24));
      if (magic !== APK_SIG_MAGIC) return schemes;

      const footerView = new DataView(footer.buffer, footer.byteOffset, footer.byteLength);
      const blockSize = u64Safe(footerView, 0);
      const totalBlockSize = blockSize + 8;
      if (blockSize < 24 || totalBlockSize > cdOffset || totalBlockSize > 8 * 1024 * 1024) {
        return schemes;
      }

      const blockStart = cdOffset - totalBlockSize;
      const block = await readChunked(readRange, blockStart, totalBlockSize);
      const bv = new DataView(block.buffer, block.byteOffset, block.byteLength);
      const leadingSize = u64Safe(bv, 0);
      if (leadingSize !== blockSize) return schemes;

      let pos = 8;
      const pairsEnd = totalBlockSize - 24;
      while (pos + 12 <= pairsEnd) {
        const pairLen = u64Safe(bv, pos);
        if (pairLen < 4 || pos + 8 + pairLen > pairsEnd) break;
        const id = u32(bv, pos + 8);
        if (id === SIG_ID_V2) schemes.v2 = true;
        else if (id === SIG_ID_V3) schemes.v3 = true;
        else if (id === SIG_ID_V3_1) schemes.v3_1 = true;
        pos += 8 + pairLen;
      }
    } catch {
      // Ignore signing block read failures and keep v1 detection result.
    }
    return schemes;
  }

  async function inflateRaw(compressedBytes) {
    if (typeof DecompressionStream === "function") {
      const ds = new DecompressionStream("deflate-raw");
      const writer = ds.writable.getWriter();
      writer.write(compressedBytes);
      writer.close();
      const reader = ds.readable.getReader();
      const chunks = [];
      let total = 0;
      while (true) {
        const { done, value } = await reader.read();
        if (done) break;
        chunks.push(value);
        total += value.byteLength;
      }
      const out = new Uint8Array(total);
      let off = 0;
      for (const c of chunks) {
        out.set(c, off);
        off += c.byteLength;
      }
      return out;
    }
    throw new Error("DecompressionStream('deflate-raw') is unavailable in this runtime.");
  }

  async function extractZipEntryBytes(readRange, entry) {
    const hdr = await readChunked(readRange, entry.localHeaderOffset, 30);
    if (hdr.byteLength < 30) throw new Error("Truncated ZIP local file header.");
    const hv = new DataView(hdr.buffer, hdr.byteOffset, hdr.byteLength);
    if (u32(hv, 0) !== SIG_LOCAL_HEADER) {
      throw new Error("Invalid ZIP local file header signature.");
    }
    const nameLen = u16(hv, 26);
    const extraLen = u16(hv, 28);
    const dataOffset = entry.localHeaderOffset + 30 + nameLen + extraLen;
    const raw = await readChunked(readRange, dataOffset, entry.compressedSize);

    if (entry.method === 0) return raw;
    if (entry.method === 8) return inflateRaw(raw);
    throw new Error("Unsupported ZIP compression method: " + entry.method);
  }

  function decodeStringPool(bytes, chunkOffset, chunkSize) {
    const view = new DataView(bytes.buffer, bytes.byteOffset, bytes.byteLength);
    const stringCount = u32(view, chunkOffset + 8);
    const flags = u32(view, chunkOffset + 16);
    const stringsStart = u32(view, chunkOffset + 20);
    const isUtf8 = (flags & 0x00000100) !== 0;

    const offsetsBase = chunkOffset + 28;
    const dataBase = chunkOffset + stringsStart;
    const strings = new Array(stringCount);

    for (let i = 0; i < stringCount; i++) {
      const rel = u32(view, offsetsBase + i * 4);
      let p = dataBase + rel;
      if (p >= chunkOffset + chunkSize) {
        strings[i] = "";
        continue;
      }
      if (isUtf8) {
        // 1-2 byte UTF-16 char length (skip)
        const c1 = bytes[p++];
        if ((c1 & 0x80) !== 0) p++;
        // 1-2 byte UTF-8 byte length
        let bLen = bytes[p++];
        if ((bLen & 0x80) !== 0) {
          bLen = ((bLen & 0x7f) << 8) | bytes[p++];
        }
        const end = Math.min(p + bLen, chunkOffset + chunkSize);
        strings[i] = textDecoderUtf8.decode(bytes.subarray(p, end));
      } else {
        let len = u16(view, p);
        p += 2;
        if ((len & 0x8000) !== 0) {
          len = ((len & 0x7fff) << 16) | u16(view, p);
          p += 2;
        }
        const end = Math.min(p + len * 2, chunkOffset + chunkSize);
        const chars = [];
        for (let q = p; q + 1 < end; q += 2) {
          chars.push(String.fromCharCode(u16(view, q)));
        }
        strings[i] = chars.join("");
      }
    }
    return strings;
  }

  function formatAxmlAttrValue(rawValueIdx, dataType, data, strings) {
    if (dataType === 0x03) {
      return data >= 0 && data < strings.length ? strings[data] : "";
    }
    if (rawValueIdx >= 0 && rawValueIdx < strings.length && dataType === 0x00) {
      return strings[rawValueIdx];
    }
    switch (dataType) {
      case 0x01: // TYPE_REFERENCE
        return "@0x" + (data >>> 0).toString(16).padStart(8, "0");
      case 0x02: // TYPE_ATTRIBUTE
        return "?0x" + (data >>> 0).toString(16).padStart(8, "0");
      case 0x04: {
        // TYPE_FLOAT
        const buf = new ArrayBuffer(4);
        const dv = new DataView(buf);
        dv.setUint32(0, data >>> 0, true);
        return String(Number(dv.getFloat32(0, true).toFixed(4)));
      }
      case 0x05: {
        // TYPE_DIMENSION
        const units = ["px", "dp", "sp", "pt", "in", "mm"];
        const unit = units[data & 0x0f] || "";
        return formatComplexValue(data) + unit;
      }
      case 0x06: {
        // TYPE_FRACTION
        const units = ["%", "%p"];
        const unit = units[data & 0x0f] || "%";
        return formatComplexValue(data) + unit;
      }
      case 0x10: // TYPE_INT_DEC
        return String(data);
      case 0x11: // TYPE_INT_HEX
        return "0x" + (data >>> 0).toString(16);
      case 0x12: // TYPE_INT_BOOLEAN
        return data !== 0 ? "true" : "false";
      case 0x1c: // TYPE_INT_COLOR_ARGB8
      case 0x1d: // TYPE_INT_COLOR_RGB8
      case 0x1e: // TYPE_INT_COLOR_ARGB4
      case 0x1f: // TYPE_INT_COLOR_RGB4
        return "#" + (data >>> 0).toString(16).padStart(8, "0").toUpperCase();
      default:
        if (rawValueIdx >= 0 && rawValueIdx < strings.length) return strings[rawValueIdx];
        return "0x" + (data >>> 0).toString(16);
    }
  }

  function formatComplexValue(data) {
    const mantissa = (data >> 8) & 0xffffff;
    const signedMantissa = mantissa & 0x800000 ? mantissa - 0x1000000 : mantissa;
    const radix = (data >> 4) & 0x03;
    const mult = [1, 1 / 128, 1 / 32768, 1 / 8388608][radix] || 1;
    const val = signedMantissa * mult;
    return Number.isInteger(val) ? String(val) : String(Number(val.toFixed(2)));
  }

  function escapeXmlAttr(str) {
    return String(str)
      .replace(/&/g, "&amp;")
      .replace(/</g, "&lt;")
      .replace(/>/g, "&gt;")
      .replace(/"/g, "&quot;");
  }

  function decodeAxml(bytes) {
    if (!(bytes instanceof Uint8Array) || bytes.byteLength < 8) {
      throw new Error("Invalid AXML buffer.");
    }
    const view = new DataView(bytes.buffer, bytes.byteOffset, bytes.byteLength);
    if (u16(view, 0) !== CHUNK_XML) {
      // Fallback: maybe plain-text XML?
      const asText = textDecoderUtf8.decode(bytes);
      if (asText.trimStart().startsWith("<")) {
        return {
          xmlText: asText,
          manifest: {
            packageName: null,
            versionName: null,
            versionCode: null,
            minSdkVersion: null,
            targetSdkVersion: null,
            compileSdkVersion: null,
            debuggable: false,
            permissions: [],
            activities: [],
            services: [],
            receivers: [],
            providers: [],
            launcherActivity: null,
          },
        };
      }
      throw new Error("Not an Android Binary XML (AXML) file.");
    }

    let strings = [];
    let resourceIds = [];
    const nsMap = new Map(); // uri -> prefix
    const xmlLines = ['<?xml version="1.0" encoding="utf-8"?>'];
    const tagStack = [];

    const manifest = {
      packageName: null,
      versionName: null,
      versionCode: null,
      minSdkVersion: null,
      targetSdkVersion: null,
      compileSdkVersion: null,
      debuggable: false,
      permissions: [],
      activities: [],
      services: [],
      receivers: [],
      providers: [],
      launcherActivity: null,
    };

    let currentComponent = null; // { kind, name, exported, hasMain, hasLauncher }
    let inIntentFilter = false;

    let pos = u16(view, 2);
    const totalLen = Math.min(u32(view, 4), bytes.byteLength);

    while (pos + 8 <= totalLen) {
      const chunkType = u16(view, pos);
      const headerSize = u16(view, pos + 2);
      const chunkSize = u32(view, pos + 4);
      if (chunkSize < 8 || pos + chunkSize > totalLen) break;

      if (chunkType === CHUNK_STRING_POOL) {
        strings = decodeStringPool(bytes, pos, chunkSize);
      } else if (chunkType === CHUNK_RESOURCE_MAP) {
        const count = Math.floor((chunkSize - headerSize) / 4);
        resourceIds = new Array(count);
        for (let i = 0; i < count; i++) {
          resourceIds[i] = u32(view, pos + headerSize + i * 4);
        }
      } else if (chunkType === CHUNK_START_NS) {
        const prefixIdx = i32(view, pos + 16);
        const uriIdx = i32(view, pos + 20);
        if (prefixIdx >= 0 && uriIdx >= 0 && strings[prefixIdx] && strings[uriIdx]) {
          nsMap.set(strings[uriIdx], strings[prefixIdx]);
        }
      } else if (chunkType === CHUNK_START_ELEMENT) {
        const nameIdx = i32(view, pos + 20);
        const attrStart = u16(view, pos + 24);
        const attrSize = u16(view, pos + 26) || 20;
        const attrCount = u16(view, pos + 28);
        const tagName = nameIdx >= 0 && nameIdx < strings.length ? strings[nameIdx] : "element";

        const attrs = {};
        const attrPairs = [];
        if (tagStack.length === 0) {
          for (const [uri, prefix] of nsMap.entries()) {
            attrPairs.push(`xmlns:${prefix}="${escapeXmlAttr(uri)}"`);
          }
        }

        const attrsOffset = pos + headerSize + attrStart;
        for (let i = 0; i < attrCount; i++) {
          const ao = attrsOffset + i * attrSize;
          if (ao + 20 > pos + chunkSize) break;
          const attrNsIdx = i32(view, ao);
          const attrNameIdx = i32(view, ao + 4);
          const rawValIdx = i32(view, ao + 8);
          const dataType = bytes[ao + 15];
          const data = i32(view, ao + 16);

          let attrName =
            attrNameIdx >= 0 && attrNameIdx < strings.length ? strings[attrNameIdx] : "";
          if (!attrName && attrNameIdx >= 0 && attrNameIdx < resourceIds.length) {
            attrName = ANDROID_ATTR_IDS[resourceIds[attrNameIdx]] || `attr_${attrNameIdx}`;
          }
          const nsUri = attrNsIdx >= 0 && attrNsIdx < strings.length ? strings[attrNsIdx] : "";
          const prefix = nsUri ? nsMap.get(nsUri) || "android" : "";
          const value = formatAxmlAttrValue(rawValIdx, dataType, data, strings);

          attrs[attrName] = value;
          const qname = prefix ? `${prefix}:${attrName}` : attrName;
          attrPairs.push(`${qname}="${escapeXmlAttr(value)}"`);
        }

        const indent = "  ".repeat(tagStack.length);
        if (attrPairs.length === 0) {
          xmlLines.push(`${indent}<${tagName}>`);
        } else if (attrPairs.length <= 2) {
          xmlLines.push(`${indent}<${tagName} ${attrPairs.join(" ")}>`);
        } else {
          xmlLines.push(`${indent}<${tagName}`);
          for (let i = 0; i < attrPairs.length; i++) {
            const suffix = i === attrPairs.length - 1 ? ">" : "";
            xmlLines.push(`${indent}    ${attrPairs[i]}${suffix}`);
          }
        }
        tagStack.push(tagName);

        // Extract structured manifest metadata
        if (tagName === "manifest") {
          if (attrs.package) manifest.packageName = attrs.package;
          if (attrs.versionName) manifest.versionName = attrs.versionName;
          if (attrs.versionCode) manifest.versionCode = attrs.versionCode;
          if (attrs.compileSdkVersion) manifest.compileSdkVersion = attrs.compileSdkVersion;
        } else if (tagName === "uses-sdk") {
          if (attrs.minSdkVersion) manifest.minSdkVersion = attrs.minSdkVersion;
          if (attrs.targetSdkVersion) manifest.targetSdkVersion = attrs.targetSdkVersion;
        } else if (tagName === "application") {
          if (attrs.debuggable === "true") manifest.debuggable = true;
        } else if (tagName === "uses-permission" || tagName === "uses-permission-sdk-23") {
          if (attrs.name && !manifest.permissions.includes(attrs.name)) {
            manifest.permissions.push(attrs.name);
          }
        } else if (
          tagName === "activity" ||
          tagName === "activity-alias" ||
          tagName === "service" ||
          tagName === "receiver" ||
          tagName === "provider"
        ) {
          currentComponent = {
            kind: tagName === "activity-alias" ? "activity" : tagName,
            name: attrs.name || "(unnamed)",
            exported: attrs.exported === "true" ? true : attrs.exported === "false" ? false : null,
            isLauncher: false,
            hasMain: false,
            hasLauncherCat: false,
          };
        } else if (tagName === "intent-filter" && currentComponent) {
          inIntentFilter = true;
        } else if (tagName === "action" && inIntentFilter && currentComponent) {
          if (attrs.name === "android.intent.action.MAIN") {
            currentComponent.hasMain = true;
          }
        } else if (tagName === "category" && inIntentFilter && currentComponent) {
          if (attrs.name === "android.intent.category.LAUNCHER") {
            currentComponent.hasLauncherCat = true;
          }
        }
      } else if (chunkType === CHUNK_END_ELEMENT) {
        const closed = tagStack.pop() || "element";
        const indent = "  ".repeat(tagStack.length);
        xmlLines.push(`${indent}</${closed}>`);

        if (closed === "intent-filter" && currentComponent) {
          if (currentComponent.hasMain && currentComponent.hasLauncherCat) {
            currentComponent.isLauncher = true;
            if (!manifest.launcherActivity) {
              manifest.launcherActivity = currentComponent.name;
            }
          }
          inIntentFilter = false;
        } else if (
          currentComponent &&
          (closed === "activity" ||
            closed === "activity-alias" ||
            closed === "service" ||
            closed === "receiver" ||
            closed === "provider")
        ) {
          const item = {
            name: currentComponent.name,
            exported: currentComponent.exported,
            isLauncher: currentComponent.isLauncher,
          };
          if (currentComponent.kind === "activity") manifest.activities.push(item);
          else if (currentComponent.kind === "service") manifest.services.push(item);
          else if (currentComponent.kind === "receiver") manifest.receivers.push(item);
          else if (currentComponent.kind === "provider") manifest.providers.push(item);
          currentComponent = null;
        }
      } else if (chunkType === CHUNK_CDATA) {
        const dataIdx = i32(view, pos + 16);
        if (dataIdx >= 0 && dataIdx < strings.length) {
          const indent = "  ".repeat(tagStack.length);
          xmlLines.push(`${indent}${strings[dataIdx]}`);
        }
      } else if (chunkType === CHUNK_END_NS) {
        // Keep namespace map for remaining elements
      }

      pos += chunkSize;
    }

    return {
      xmlText: xmlLines.join("\n"),
      manifest,
    };
  }

  function classifyEntry(name) {
    if (name.endsWith(".dex")) return "dex";
    if (name.startsWith("lib/")) return "lib";
    if (name.startsWith("res/") || name === "resources.arsc" || name === "AndroidManifest.xml") {
      return "res";
    }
    if (name.startsWith("assets/")) return "assets";
    if (name.startsWith("META-INF/")) return "meta";
    return "other";
  }

  function summarizeApk(entries, fileSize, signatures, manifestInfo) {
    const categories = {
      dex: { id: "dex", label: "DEX Bytecode", compressed: 0, uncompressed: 0, count: 0 },
      lib: { id: "lib", label: "Native Libs (lib/)", compressed: 0, uncompressed: 0, count: 0 },
      res: { id: "res", label: "Resources (res/ & arsc)", compressed: 0, uncompressed: 0, count: 0 },
      assets: { id: "assets", label: "Assets (assets/)", compressed: 0, uncompressed: 0, count: 0 },
      meta: { id: "meta", label: "META-INF / Signatures", compressed: 0, uncompressed: 0, count: 0 },
      other: { id: "other", label: "Other", compressed: 0, uncompressed: 0, count: 0 },
    };

    const abis = new Map();
    let totalCompressed = 0;
    let totalUncompressed = 0;
    let dexCount = 0;

    for (const e of entries) {
      const cat = classifyEntry(e.name);
      e.category = cat;
      categories[cat].compressed += e.compressedSize;
      categories[cat].uncompressed += e.uncompressedSize;
      categories[cat].count += 1;
      totalCompressed += e.compressedSize;
      totalUncompressed += e.uncompressedSize;

      if (cat === "dex") dexCount += 1;
      if (cat === "lib") {
        const parts = e.name.split("/");
        const abi = parts.length >= 3 ? parts[1] : "unknown";
        if (!abis.has(abi)) {
          abis.set(abi, { abi, compressed: 0, uncompressed: 0, count: 0 });
        }
        const slot = abis.get(abi);
        slot.compressed += e.compressedSize;
        slot.uncompressed += e.uncompressedSize;
        slot.count += 1;
      }
    }

    const categoryList = Object.values(categories)
      .filter((c) => c.count > 0)
      .sort((a, b) => b.compressed - a.compressed);

    const abiList = Array.from(abis.values()).sort((a, b) => b.compressed - a.compressed);
    const largestFiles = entries
      .slice()
      .sort((a, b) => b.compressedSize - a.compressedSize)
      .slice(0, 15);

    return {
      fileSize,
      totalCompressed,
      totalUncompressed,
      entryCount: entries.length,
      dexCount,
      signatures,
      categories: categoryList,
      abis: abiList,
      largestFiles,
      entries,
      manifest: manifestInfo ? manifestInfo.manifest : null,
      manifestXml: manifestInfo ? manifestInfo.xmlText : null,
      manifestError: manifestInfo ? manifestInfo.error || null : null,
    };
  }

  async function analyzeApk(readRange, fileSize) {
    const zip = await parseZipCentralDirectory(readRange, fileSize);
    const signatures = await detectApkSigningSchemes(readRange, zip.cdOffset, zip.entries);

    let manifestInfo = null;
    const manifestEntry = zip.entries.find((e) => e.name === "AndroidManifest.xml");
    if (manifestEntry) {
      try {
        const manifestBytes = await extractZipEntryBytes(readRange, manifestEntry);
        manifestInfo = decodeAxml(manifestBytes);
      } catch (err) {
        manifestInfo = {
          manifest: null,
          xmlText: null,
          error: err instanceof Error ? err.message : String(err),
        };
      }
    }

    return summarizeApk(zip.entries, fileSize, signatures, manifestInfo);
  }

  return {
    readChunked,
    parseZipCentralDirectory,
    detectApkSigningSchemes,
    extractZipEntryBytes,
    decodeAxml,
    classifyEntry,
    summarizeApk,
    analyzeApk,
  };
});
